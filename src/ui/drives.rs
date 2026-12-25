use super::background::{button, one_line, spawn_then};
use super::{Hub, icon};
use crate::theme::ink;
use crate::wsl::drive::{self, Drive};
use crate::wsl::{Distro, distros};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::*;

const RESTART: &str = "wsl --shutdown";

impl Hub {
    fn repair_drive(&mut self, distro: String, cx: &mut Context<Self>) {
        let repairing = {
            let distro = distro.clone();
            async move { drive::repair(&distro) }
        };
        self.repairing = Some(spawn_then(cx, repairing, move |this, repaired, cx| {
            this.repairing = None;
            match repaired {
                Ok(()) => this.say(format!("Drive C is back in {distro}"), cx),
                Err(problem) => this.fail(problem, cx),
            }
            cx.notify();
        }));
        cx.notify();
    }
}

pub fn bars(hub: &Entity<Hub>, cx: &App) -> Option<Div> {
    let ink = ink(cx);
    let lost = distros()
        .into_iter()
        .filter_map(|distro| match distro {
            Distro {
                name,
                drive: Drive::Lost(why),
                ..
            } => Some((name, why)),
            _ => None,
        })
        .collect::<Vec<_>>();
    let repairing = hub.read(cx).repairing.is_some();
    (!lost.is_empty()).then(|| {
        v_flex().children(lost.into_iter().enumerate().map(|(at, (name, why))| {
            let hub = hub.clone();
            let says = format!(
                "Drive C is lost in {name}: {why}. Claude Code cannot start there until it is back"
            );
            h_flex()
                .h(px(38.))
                .flex_shrink_0()
                .px_3()
                .gap_3()
                .bg(ink.raised)
                .border_t_1()
                .border_color(ink.outline_strong)
                .text_size(px(12.5))
                .child(icon(IconName::TriangleAlert, 14.).text_color(ink.danger))
                .child(one_line(says))
                .child(
                    button(("copy-restart", at), "Copy the restart command")
                        .ghost()
                        .tooltip("wsl --shutdown stops everything that runs in WSL")
                        .on_click(|_, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(RESTART.to_owned()));
                        }),
                )
                .child(
                    button(("repair-drive", at), "Repair")
                        .primary()
                        .tooltip("Connects the drive again. What runs there keeps running")
                        .loading(repairing)
                        .on_click(move |_, _, cx| {
                            hub.update(cx, |hub, cx| hub.repair_drive(name.clone(), cx));
                        }),
                )
        }))
    })
}
