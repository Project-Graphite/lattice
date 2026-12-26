use super::{View, Workspace};
use crate::agents::background::Start;
use crate::files;
use crate::ui::asker::{About, Asker, Target, To};
use crate::ui::changes::What;
use beacon_core::prompts::PromptPath;
use gpui_kit::*;

impl View {
    fn about(&self, cx: &App) -> About {
        if let Self::File(view) = self {
            return view.read(cx).about(cx);
        }
        if let Self::History(view) = self {
            return view.read(cx).about();
        }
        if let Some(text) = self.selection(cx) {
            return About::text(&self.title(cx), &text);
        }
        match self {
            Self::Web(view) => {
                let view = view.read(cx);
                About {
                    label: view.title(),
                    text: format!("This is about the page {}.", view.url),
                    folder: None,
                }
            }
            Self::Changes(view) => {
                let view = view.read(cx);
                About {
                    label: format!("Changes in {}", view.title()),
                    text: match &view.what {
                        What::Session(id) => {
                            format!("This is about the files the agent session {id} changed.")
                        }
                        What::File { file, staged } => format!(
                            "This is about the {} changes in {}.",
                            if *staged { "staged" } else { "uncommitted" },
                            file.path
                        ),
                        What::Commit { hash, .. } => format!("This is about commit {hash}."),
                        What::Stash { hash, message } => format!(
                            "This is about the stashed changes \"{message}\", kept by Git as {hash}."
                        ),
                        What::Compare { left: None, right } => format!(
                            "This is about what changed in {} since the last commit.",
                            right.display()
                        ),
                        What::Compare {
                            left: Some(left),
                            right,
                        } => format!(
                            "This is about the differences between {} and {}.",
                            left.display(),
                            right.display()
                        ),
                    },
                    folder: Some(view.root.clone()),
                }
            }
            _ => About::default(),
        }
    }
}

impl Workspace {
    pub(super) fn about(&self, cx: &App) -> About {
        self.active_view()
            .map(|view| view.about(cx))
            .unwrap_or_default()
    }

    fn running(&self, cx: &App) -> Vec<Target> {
        let hub = self.hub.read(cx);
        let mut targets = Vec::new();
        let listening = hub.live.sessions.iter().filter_map(|session| {
            let beacon = session.beacon.clone()?;
            let path = beacon
                .path
                .filter(|path| matches!(path, PromptPath::AtTurnEnd | PromptPath::Wake))?;
            Some((session, To::Listening(Box::new(beacon), path)))
        });
        let sight = self.desk.read(cx).sight(hub);
        for (session, to) in listening {
            if let Some(agent) = session.agent
                && sight.has(&session.id, session.cwd.as_deref())
            {
                targets.push((
                    session.id.clone(),
                    session.cwd.clone(),
                    agent,
                    session.title.clone(),
                    to,
                ));
            }
        }
        for tab in &self.tabs {
            if let View::Session(view) = &tab.view
                && let view = view.read(cx)
                && let Some(agent) = view.agent
                && (view.is_running(cx) || view.is_asleep(cx))
                && self.space_of(tab.id).is_some_and(|at| self.is_here(at))
            {
                let id = view.id.clone().unwrap_or_default();
                if !targets.iter().any(|(known, ..)| *known == id) {
                    targets.push((id, view.cwd.clone(), agent, view.title(cx), To::Tab(tab.id)));
                }
            }
        }
        let here = self.desk.read(cx).folder.as_deref();
        targets.sort_by_key(|(_, cwd, ..)| {
            !here
                .zip(cwd.as_deref())
                .is_some_and(|(here, cwd)| cwd.starts_with(here))
        });
        targets
            .into_iter()
            .map(|(_, cwd, agent, name, to)| Target {
                detail: cwd.as_deref().map(|cwd| hub.short(cwd)).unwrap_or_default(),
                cwd,
                to,
                agent,
                name,
            })
            .collect()
    }

    pub(super) fn ask_about(&mut self, about: About, window: &mut Window, cx: &mut Context<Self>) {
        let (desk, running) = (self.desk.clone(), self.running(cx));
        let asker = cx.new(|cx| Asker::new(desk, about, running, window, cx));
        self.raise(asker, false, window, cx);
    }

    pub(super) fn hand_over(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.hub.read(cx).session(id).cloned() else {
            return;
        };
        let desk = self.desk.clone();
        let about = About {
            label: session.title.clone(),
            text: String::new(),
            folder: session.cwd.clone(),
        };
        let asker = cx.new(|cx| Asker::new(desk, about, Vec::new(), window, cx));
        asker.update(cx, |asker, cx| asker.continues(session, window, cx));
        self.raise(asker, false, window, cx);
    }

    pub(super) fn ask_in_background(
        &mut self,
        start: Start,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let desk = self.desk.clone();
        let about = About {
            label: format!("In {}", files::name(&start.cwd)),
            text: String::new(),
            folder: Some(start.cwd),
        };
        let asker = cx.new(|cx| Asker::new(desk, about, Vec::new(), window, cx));
        asker.update(cx, |asker, cx| {
            asker.in_background(start.name, start.account, window, cx)
        });
        self.raise(asker, false, window, cx);
    }

    pub(super) fn type_into(
        &mut self,
        id: u64,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.activate(Some(id), window, cx);
        if let Some(View::Session(view)) = self.view(id)
            && let Some(terminal) = view.read(cx).terminal.clone()
        {
            terminal.update(cx, |terminal, cx| terminal.paste_text(text, cx));
        }
    }
}
