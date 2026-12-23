use crate::agents::words::{self, Asked};
use crate::agents::{Agent, launch};
use crate::ui::{Hub, tool};
use gpui_kit::assets::IconName;
use gpui_kit::component::Disableable;
use gpui_kit::component::button::Button;
use gpui_kit::*;

pub struct Writer {
    hub: Entity<Hub>,
    asked: Option<Asked>,
    _asking: Option<Task<()>>,
}

impl Drop for Writer {
    fn drop(&mut self) {
        self.stop();
    }
}

impl Writer {
    pub fn new(hub: Entity<Hub>) -> Self {
        Self {
            hub,
            asked: None,
            _asking: None,
        }
    }

    pub fn is_writing(&self) -> bool {
        self.asked.is_some()
    }

    pub fn stop(&mut self) {
        if let Some(asked) = self.asked.take() {
            asked.stop();
            self._asking = None;
        }
    }

    pub fn write(
        &mut self,
        brief: impl FnOnce() -> Result<String, String> + Send + 'static,
        then: impl FnOnce(&str, &mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let hub = self.hub.read(cx);
        let last = hub.state.last_started.as_deref().and_then(Agent::from_key);
        let found = last
            .into_iter()
            .chain(Agent::ALL)
            .filter(|&agent| words::can_write(agent) && hub.on(agent.key()))
            .find_map(|agent| Some((agent, launch::binary(agent, &hub.paths.home)?)));
        let Some((agent, program)) = found else {
            return self.hub.update(cx, |hub, cx| {
                hub.fail("Install Claude Code or Codex to have this written", cx);
            });
        };
        let asked = Asked::default();
        self.asked = Some(asked.clone());
        let asking =
            cx.background_spawn(async move { words::answer(agent, &program, &brief()?, &asked) });
        self._asking = Some(cx.spawn_in(window, async move |this, cx| {
            let answer = asking.await;
            this.update_in(cx, |this, window, cx| {
                this.asked = None;
                match answer {
                    Ok(text) => then(&text, window, cx),
                    Err(problem) => this.hub.update(cx, |hub, cx| hub.fail(problem, cx)),
                }
                window.refresh();
            })
            .ok();
        }));
    }
}

pub fn button(
    writer: &Entity<Writer>,
    tip: &'static str,
    ready: bool,
    start: impl Fn(&mut Window, &mut App) + 'static,
    cx: &App,
) -> Option<Button> {
    let this = writer.read(cx);
    let hub = this.hub.read(cx);
    if !Agent::ALL
        .into_iter()
        .any(|agent| words::can_write(agent) && hub.on(agent.key()))
    {
        return None;
    }
    let writer = writer.clone();
    Some(if this.is_writing() {
        tool("stop-writing", IconName::CircleStop, "Stop writing").on_click(move |_, window, cx| {
            writer.update(cx, |writer, _| writer.stop());
            window.refresh();
        })
    } else {
        tool("write", IconName::Sparkles, tip)
            .disabled(!ready)
            .on_click(move |_, window, cx| {
                start(window, cx);
                window.refresh();
            })
    })
}
