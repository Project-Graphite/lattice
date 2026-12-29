use super::saved::SavedSpace;
use super::{BOTTOM, Workspace};
use crate::settings::SavedTab;
use crate::terminal::{Back, left_behind};
use crate::ui::{Hub, Open};
use gpui_kit::*;

impl SavedTab {
    fn kept(&self) -> Option<&str> {
        match self {
            Self::Shell { kept, .. } => kept.as_deref(),
            Self::Script { kept, .. } => Some(kept),
            _ => None,
        }
    }
}

fn awaits(hub: &Hub, id: &str) -> bool {
    let windows = hub.screens.waiting.iter().flat_map(|window| &window.open);
    windows
        .flat_map(SavedSpace::tabs)
        .any(|tab| tab.kept() == Some(id))
}

impl Workspace {
    pub(super) fn comes_back(&self, tab: SavedTab, cx: &App) -> Option<SavedTab> {
        let hub = self.hub.read(cx);
        let returns = |id: &str| hub.keeper.is_some() && !hub.kept.contains(id);
        match tab {
            SavedTab::Unknown => None,
            SavedTab::Script { kept, .. } if !returns(&kept) => None,
            SavedTab::Shell { cwd, kept } => Some(SavedTab::Shell {
                cwd,
                kept: kept.filter(|id| returns(id)),
            }),
            tab => Some(tab),
        }
    }

    pub(super) fn look_behind(&self, window: &Window, cx: &Context<Self>) {
        let Some(keeper) = self.hub.read(cx).keeper.clone() else {
            return;
        };
        for look in left_behind(&keeper) {
            let looked = cx.background_spawn(async move { look() });
            cx.spawn_in(window, async move |this, cx| {
                let backs = looked.await;
                this.update_in(cx, |this, window, cx| this.bring_back(backs, window, cx))
                    .ok();
            })
            .detach();
        }
    }

    fn bring_back(&mut self, backs: Vec<Back>, window: &mut Window, cx: &mut Context<Self>) {
        for back in backs {
            let hub = self.hub.read(cx);
            if hub.kept.contains(&back.id) || awaits(hub, &back.id) {
                continue;
            }
            let pane = if back.script.is_some() {
                BOTTOM
            } else {
                self.editor_pane()
            };
            let last = self.pane(pane).tabs.len();
            let (view, subscription) = self.make(Open::Back(Box::new(back)), window, cx);
            self.insert(pane, view, subscription, Some(last), cx);
            self.normalize();
            self.remember(cx);
            cx.notify();
        }
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::super::spaces::tests::{Rig, shut};
    use super::*;
    use crate::keeper::tests::Home;
    use crate::scripts::Script;
    use crate::settings::State;
    use gpui_kit::TestAppContext;
    use std::prelude::v1::test;

    const WATCH: &str = r#"{"name":"watch","line":"npm run watch","does":"","folder":"C:/a","how":"Command","env":[]}"#;

    fn script() -> SavedTab {
        SavedTab::Script {
            script: Box::new(serde_json::from_str::<Script>(WATCH).unwrap()),
            kept: "b".to_owned(),
        }
    }

    fn shell(kept: Option<&str>) -> SavedTab {
        SavedTab::Shell {
            cwd: None,
            kept: kept.map(str::to_owned),
        }
    }

    #[test]
    fn a_kept_terminal_is_saved_and_an_older_file_is_still_read() {
        for tab in [shell(Some("a")), shell(None), script()] {
            let written = serde_json::to_string(&tab).unwrap();
            assert_eq!(serde_json::from_str::<SavedTab>(&written).unwrap(), tab);
        }
        let older = serde_json::from_str::<SavedTab>(r#"{"kind":"shell","cwd":null}"#);
        assert_eq!(older.unwrap(), shell(None));
    }

    #[gpui_kit::test]
    fn a_kept_terminal_comes_back_to_one_tab_only(cx: &mut TestAppContext) {
        let rig = Rig::new("returning", cx);
        let (workspace, mut window) = rig.open(State::default(), cx);
        let home = Home::new("returning-keeper");
        let back = |tab, window: &gpui_kit::VisualTestContext| {
            workspace.read_with(window, |this, cx| this.comes_back(tab, cx))
        };
        assert_eq!(back(shell(Some("a")), &window), Some(shell(None)));
        assert_eq!(back(script(), &window), None);
        let hub = workspace.read_with(&window, |this, _| this.hub.clone());
        hub.update(&mut window, |hub, _| hub.keeper = Some(home.keeper.clone()));
        assert_eq!(back(shell(Some("a")), &window), Some(shell(Some("a"))));
        assert_eq!(back(script(), &window), Some(script()));
        hub.update(&mut window, |hub, _| {
            hub.kept.extend(["a", "b"].map(str::to_owned));
        });
        assert_eq!(back(shell(Some("a")), &window), Some(shell(None)));
        assert_eq!(back(script(), &window), None);
        hub.update(&mut window, |hub, _| hub.keeper = None);
        drop((hub, workspace));
        shut(&mut window);
        rig.remove();
        home.leave();
    }
}
