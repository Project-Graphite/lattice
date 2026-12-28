use super::Pill;
use crate::live::Activity;
use crate::system::local_time;
use crate::theme::{corner, ink};
use crate::ui::motion::rise;
use crate::ui::parts::{HubExt, Pressed, one_line};
use crate::ui::{Open, icon, now_ms};
use beacon_core::Request;
use gpui_kit::assets::IconName;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::*;

pub const WIDTH: Pixels = px(220.);
pub const PAUSES: [(&str, u64); 3] = [("5 min", 5), ("15 min", 15), ("1 hour", 60)];

impl Pill {
    pub(super) fn quiet_until(&self, cx: &App) -> Option<u64> {
        let until = self.hub.read(cx).live.quiet_until_ms;
        until.filter(|until| *until > now_ms())
    }

    pub(super) fn finished(&self, cx: &App) -> Vec<String> {
        let live = self.live(cx);
        let sessions = live.sessions.iter();
        sessions
            .filter(|session| session.activity == Activity::Finished)
            .map(|session| session.id.clone())
            .collect()
    }

    pub(super) fn acknowledge_finished(&mut self, cx: &mut Context<Self>) {
        for id in self.finished(cx) {
            self.hub.update(cx, |hub, cx| hub.saw(&id, cx));
        }
    }

    pub(super) fn snooze_all(&mut self, minutes: u64, cx: &mut Context<Self>) {
        let session_id = None;
        self.tell(
            Request::Snooze {
                session_id,
                minutes,
            },
            cx,
        );
    }

    fn choice(
        &self,
        label: impl Into<SharedString>,
        glyph: IconName,
        act: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let (ink, label) = (ink(cx), label.into());
        h_flex()
            .id(label.clone())
            .pressable(label.clone(), ink)
            .h(px(30.))
            .px_2()
            .gap_2()
            .rounded(corner(6.))
            .cursor_pointer()
            .hover(|style| style.bg(ink.overlay))
            .child(icon(glyph, 14.).text_color(ink.muted))
            .child(one_line(label))
            .on_click(cx.listener(move |this, _, window, cx| act(this, window, cx)))
    }

    pub(super) fn menu(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let ink = ink(cx);
        let line = || div().my_1().h(px(1.)).bg(ink.outline);
        let compact = self.hub.read(cx).settings.pill_compact;
        let (finished, until) = (self.finished(cx).len(), self.quiet_until(cx));
        let has_beacon = self.hub.read(cx).live.config.is_some();
        let mut rows = vec![
            self.choice(
                "Compact",
                if compact {
                    IconName::Check
                } else {
                    IconName::Minimize
                },
                |this, window, cx| {
                    this.hub.change_settings(
                        |settings| settings.pill_compact = !settings.pill_compact,
                        cx,
                    );
                    this.turn(false, window, cx);
                },
                cx,
            )
            .into_any_element(),
            line().into_any_element(),
        ];
        if has_beacon {
            rows.extend(PAUSES.map(|(label, minutes)| {
                self.choice(
                    format!("Snooze for {label}"),
                    IconName::BellOff,
                    move |this, window, cx| {
                        this.snooze_all(minutes, cx);
                        this.turn(false, window, cx);
                    },
                    cx,
                )
                .into_any_element()
            }));
        }
        rows.extend(until.map(|until| {
            self.choice(
                format!("End snooze ({})", local_time(until)),
                IconName::Bell,
                |this, window, cx| {
                    let session_id = None;
                    this.tell(Request::Unsnooze { session_id }, cx);
                    this.turn(false, window, cx);
                },
                cx,
            )
            .into_any_element()
        }));
        if finished > 0 {
            rows.push(
                self.choice(
                    format!("Acknowledge finished ({finished})"),
                    IconName::Check,
                    |this, window, cx| {
                        this.acknowledge_finished(cx);
                        this.turn(false, window, cx);
                    },
                    cx,
                )
                .into_any_element(),
            );
        }
        rows.push(line().into_any_element());
        rows.push(
            self.choice(
                "Open Lattice",
                IconName::AppWindow,
                |this, window, cx| this.open_in_lattice(None, window, cx),
                cx,
            )
            .into_any_element(),
        );
        rows.push(
            self.choice(
                "Settings",
                IconName::Settings,
                |this, window, cx| this.go(Open::Preferences, window, cx),
                cx,
            )
            .into_any_element(),
        );
        let menu = v_flex()
            .id("menu")
            .w_full()
            .p_1()
            .rounded(corner(10.))
            .bg(ink.surface)
            .border_1()
            .border_color(ink.outline_strong)
            .text_size(px(13.))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .children(rows);
        rise("menu-in", 0, self.fitted(menu, false, cx)).into_any_element()
    }
}
