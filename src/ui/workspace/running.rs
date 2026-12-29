use super::{BOTTOM, View, Workspace};
use crate::scripts::Script;
use crate::ui::session::SessionTab;
use gpui_kit::*;

impl Workspace {
    pub(super) fn run_script(
        &mut self,
        script: Script,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let known = self.tabs.iter().find_map(|tab| match &tab.view {
            View::Session(view)
                if view.read(cx).runs(&script, cx) && self.holder(tab.id).is_some() =>
            {
                Some((tab.id, view.clone()))
            }
            _ => None,
        });
        if let Some((id, view)) = known {
            self.activate(Some(id), window, cx);
            if !view.read(cx).is_running(cx) {
                view.update(cx, |view, cx| view.again(window, cx));
            }
            return;
        }
        let hub = self.hub.clone();
        let view = cx.new(|cx| SessionTab::script(hub, script, window, cx));
        let (view, subscription) = self.session_view(view, window, cx);
        let id = self.insert(BOTTOM, view, subscription, None, cx);
        self.activate(Some(id), window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::super::spaces::tests::{Rig, shut};
    use super::*;
    use crate::settings::State;
    use crate::ui::scripts::Ending;
    use crate::ui::{HubEvent, Open};
    use gpui_kit::{TestAppContext, VisualTestContext};
    use std::cell::RefCell;
    use std::prelude::v1::test;
    use std::rc::Rc;
    use std::time::{Duration, Instant};

    #[gpui_kit::test]
    fn a_script_runs_in_one_tab_and_its_failure_goes_to_an_agent(cx: &mut TestAppContext) {
        let rig = Rig::new("running", cx);
        std::fs::write(
            rig.at("one/package.json"),
            r#"{"scripts":{"test":"x","wait":"y"}}"#,
        )
        .unwrap();
        let tasks = r#"{"tasks":[
            {"label":"test","type":"process","command":"cmd","args":["/c","echo broken& exit 3"],
                "linux":{"command":"sh","args":["-c","echo broken; exit 3"]}},
            {"label":"wait","type":"process","command":"cmd","args":["/k"],
                "linux":{"command":"cat","args":[]}}]}"#;
        std::fs::create_dir_all(rig.at("one/.vscode")).unwrap();
        std::fs::write(rig.at("one/.vscode/tasks.json"), tasks).unwrap();
        let state = State {
            folder: Some(rig.at("one")),
            ..State::default()
        };
        let (workspace, mut window) = rig.open(state, cx);
        let sources =
            workspace.read_with(&window, |this, cx| this.scripts.read(cx).sources.clone());
        assert_eq!(sources.len(), 2);
        let [failing, waiting] = [0, 1].map(|at| sources[1].scripts[at].clone());
        let start = |script: &Script, window: &mut VisualTestContext| {
            workspace.update_in(window, |this, window, cx| {
                this.open(Open::Script(Box::new(script.clone())), window, cx);
            });
        };
        let ending = |script: &Script, window: &mut VisualTestContext| {
            let started = Instant::now();
            loop {
                window.run_until_parked();
                let ended = workspace.read_with(window, |this, cx| {
                    this.hub.read(cx).runs[&script.key()].ended
                });
                if let Some((_, ending)) = ended {
                    return ending;
                }
                assert!(started.elapsed() < Duration::from_secs(20));
                std::thread::sleep(Duration::from_millis(20));
            }
        };
        let tabs = |window: &VisualTestContext| {
            workspace.read_with(window, |this, _| this.pane(BOTTOM).tabs.clone())
        };
        start(&failing, &mut window);
        assert_eq!(ending(&failing, &mut window), Ending::Failed(3));
        let first = tabs(&window);
        assert_eq!(first.len(), 1);
        start(&failing, &mut window);
        assert_eq!(ending(&failing, &mut window), Ending::Failed(3));
        assert_eq!(tabs(&window), first);
        let asked = Rc::new(RefCell::new(None));
        let heard = asked.clone();
        let _listening = workspace.update_in(&mut window, |this, _, cx| {
            cx.subscribe(&this.hub, move |_, _, event, _| {
                if let HubEvent::Open(Open::About(about)) = event {
                    heard.replace(Some(about.clone()));
                }
            })
        });
        workspace.update_in(&mut window, |this, _, cx| {
            let tab = this.hub.read(cx).runs[&failing.key()]
                .tab
                .upgrade()
                .unwrap();
            tab.update(cx, |tab, cx| tab.ask_why(cx));
        });
        window.run_until_parked();
        let asked = asked.take().unwrap();
        assert_eq!(asked.label, "test failed");
        assert_eq!(asked.folder, Some(rig.at("one")));
        assert!(asked.text.contains("code 3") && asked.text.contains("broken"));
        start(&waiting, &mut window);
        window.run_until_parked();
        workspace.update_in(&mut window, |this, _, cx| {
            let run = &this.hub.read(cx).runs[&waiting.key()];
            assert!(run.ended.is_none());
            let tab = run.tab.upgrade().unwrap();
            tab.update(cx, |tab, cx| tab.stop(cx));
        });
        assert_eq!(ending(&waiting, &mut window), Ending::Stopped);
        drop(workspace);
        shut(&mut window);
        rig.remove();
    }
}
