use super::desk::Desk;
use super::kinds::folder_icon;
use super::motion::glide;
use super::palette::{Act, Glyph, PaletteEvent};
use super::workspace::{NewWebTab, SetUpAgents};
use super::{Hub, Open, icon};
use crate::agents::background::Start;
use crate::agents::{Agent, accounts, launch};
use crate::files;
use crate::system::CHOOSE_FOLDER;
use crate::theme::{DISPLAY_FONT, corner, ink};
use crate::ui::parts::{Pressed, quiet};
use crate::ui::scroll::{Scrolled, Scrolls};
use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme, Sizable, StyledExt, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::path::PathBuf;

const WIDTH: f32 = 660.;
const EDGE: f32 = 16.;
const TILE: f32 = 88.;
const ROW: f32 = 34.;
const LEAST_ROWS: f32 = 6.;
const MOST_ROWS: f32 = 14.;
const AROUND: f32 = 420.;

#[derive(Clone, Copy, PartialEq)]
enum What {
    Agent(Agent),
    Terminal,
    Web,
    Add,
}

impl What {
    fn parts(self) -> (&'static str, IconName, &'static str) {
        match self {
            Self::Agent(agent) => (agent.key(), agent.icon(), agent.name()),
            Self::Terminal => ("terminal", IconName::SquareTerminal, "Terminal"),
            Self::Web => ("web", IconName::Globe, "Web page"),
            Self::Add => ("add", IconName::Plus, "Add an agent"),
        }
    }
}

pub struct Launcher {
    hub: Entity<Hub>,
    input: Entity<InputState>,
    name: Entity<InputState>,
    folders: Vec<PathBuf>,
    shown: Vec<usize>,
    folder: usize,
    tile: usize,
    tiles: Vec<What>,
    accounts: Vec<accounts::Account>,
    account: usize,
    windows_terminal: Option<PathBuf>,
    scroll: ScrollHandle,
    _subscriptions: [Subscription; 2],
}

impl EventEmitter<PaletteEvent> for Launcher {}

impl Launcher {
    pub fn new(desk: Entity<Desk>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let hub = desk.read(cx).hub.clone();
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Find a folder"));
        input.update(cx, |state, cx| state.focus(window, cx));
        let name = cx.new(|cx| InputState::new(window, cx).placeholder("Name (optional)"));
        let naming = cx.subscribe_in(&name, window, |this, _, event, window, cx| match event {
            InputEvent::PressEnter { .. } => this.start(this.tile, cx),
            InputEvent::Blur => this.left(window, cx),
            _ => {}
        });
        let known = hub.read(cx);
        let mut folders = desk.read(cx).known_folders(cx);
        if !folders.contains(&known.paths.home) {
            folders.push(known.paths.home.clone());
        }
        let tiles = known
            .agents()
            .map(What::Agent)
            .chain([What::Terminal])
            .chain(known.on("web").then_some(What::Web))
            .chain(known.lacks_an_agent().then_some(What::Add))
            .collect::<Vec<_>>();
        let tile = tiles
            .iter()
            .position(|what| Some(what.parts().0) == known.state.last_started.as_deref())
            .unwrap_or(0);
        let accounts = accounts::claude(&known.paths.home);
        Self {
            _subscriptions: [
                cx.subscribe_in(&input, window, |this, _, event, window, cx| match event {
                    InputEvent::Change => this.filter(cx),
                    InputEvent::PressEnter {
                        secondary: true, ..
                    } => this.open_workspace(cx),
                    InputEvent::PressEnter { .. } => this.start(this.tile, cx),
                    InputEvent::Blur => this.left(window, cx),
                    InputEvent::Focus => {}
                }),
                naming,
            ],
            name,
            accounts,
            shown: (0..folders.len()).collect(),
            folders,
            hub,
            input,
            folder: 0,
            tile,
            tiles,
            account: 0,
            windows_terminal: launch::windows_terminal(),
            scroll: ScrollHandle::new(),
        }
    }

    fn left(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let inside = self.input.read(cx).focus_handle(cx).is_focused(window)
            || self.name.read(cx).focus_handle(cx).is_focused(window);
        if !inside {
            cx.emit(PaletteEvent::Closed);
        }
    }

    fn picked(&self) -> Option<PathBuf> {
        Some(self.folders[*self.shown.get(self.folder)?].clone())
    }

    fn typed_name(&self, cx: &App) -> Option<String> {
        Some(self.name.read(cx).value().trim().to_owned()).filter(|name| !name.is_empty())
    }

    fn in_background(&mut self, cx: &mut Context<Self>) {
        if let Some(cwd) = self.picked() {
            cx.emit(PaletteEvent::Chosen(Act::Background(Start {
                cwd,
                name: self.typed_name(cx),
                account: self.account_config(),
                ..Start::default()
            })));
        }
    }

    fn filter(&mut self, cx: &mut Context<Self>) {
        let query = self.input.read(cx).value().to_lowercase();
        self.shown = (0..self.folders.len())
            .filter(|&at| {
                let name = files::name(&self.folders[at]).to_lowercase();
                query.split_whitespace().all(|word| name.contains(word))
            })
            .collect();
        self.folder = 0;
        self.scroll.set_offset(Point::default());
        cx.notify();
    }

    fn start(&mut self, tile: usize, cx: &mut Context<Self>) {
        let what = self.tiles[tile];
        if what == What::Add {
            let act = Act::Dispatch(Box::new(SetUpAgents));
            return cx.emit(PaletteEvent::Chosen(act));
        }
        let name = self.typed_name(cx);
        let name = name.filter(|_| what == What::Agent(Agent::Claude));
        self.hub.update(cx, |hub, cx| {
            hub.naming = name;
            hub.state.last_started = Some(what.parts().0.to_owned());
            hub.save_state(cx);
        });
        if what == What::Web {
            let act = Act::Dispatch(Box::new(NewWebTab));
            return cx.emit(PaletteEvent::Chosen(act));
        }
        let Some(cwd) = self.picked() else {
            return;
        };
        if let Some(wt) = self.outside(cx) {
            self.hub.update(cx, |hub, cx| {
                let (settings, home) = (&hub.settings, &hub.paths.home);
                let name = hub.naming.take();
                let (launch, answers) = match what {
                    What::Agent(agent) => {
                        let account = self.account_config().filter(|_| agent == Agent::Claude);
                        let launch =
                            launch::start(agent, cwd.clone(), account.as_deref(), settings, home);
                        let answers = launch.as_ref().ok();
                        let answers = answers.and_then(|launch| hub.answers(agent, &cwd, launch));
                        (launch, answers)
                    }
                    _ => (Ok(launch::shell(Some(cwd), settings)), None),
                };
                let launch = launch.map(|mut launch| {
                    if let Some(name) = name {
                        launch::give_name(&mut launch, name);
                    }
                    launch
                });
                hub.open_in_windows_terminal(wt, launch, answers, cx);
            });
            return cx.emit(PaletteEvent::Closed);
        }
        cx.emit(PaletteEvent::Chosen(Act::Open(match what {
            What::Agent(agent) => Open::NewSession {
                agent,
                cwd,
                account: self.account_config().filter(|_| agent == Agent::Claude),
            },
            _ => Open::Shell(Some(cwd)),
        })));
    }

    fn outside(&self, cx: &App) -> Option<PathBuf> {
        self.windows_terminal
            .clone()
            .filter(|_| self.hub.read(cx).state.in_windows_terminal)
    }

    fn account_config(&self) -> Option<PathBuf> {
        self.accounts
            .get(self.account)
            .filter(|account| account.name.is_some())
            .map(|account| account.folder.clone())
    }

    fn open_workspace(&mut self, cx: &mut Context<Self>) {
        if let Some(folder) = self.picked() {
            cx.emit(PaletteEvent::Chosen(Act::Open(Open::Workspace(folder))));
        }
    }

    fn rows(&self, window: &Window) -> f32 {
        let most = (self.shown.len() as f32).clamp(LEAST_ROWS, MOST_ROWS);
        ((f32::from(window.viewport_size().height) - AROUND) / ROW)
            .floor()
            .clamp(2., most)
    }

    fn step(&mut self, by: isize, window: &Window, cx: &mut Context<Self>) {
        if self.shown.is_empty() {
            return;
        }
        self.folder = (self.folder as isize + by).rem_euclid(self.shown.len() as isize) as usize;
        let y = self.folder as f32 * ROW;
        let hidden = -f32::from(self.scroll.offset().y);
        self.scroll.set_offset(point(
            px(0.),
            px(-hidden.clamp((y - ROW * (self.rows(window) - 1.)).max(0.), y)),
        ));
        cx.notify();
    }

    fn turn(&mut self, by: isize, cx: &mut Context<Self>) {
        self.tile = (self.tile as isize + by).rem_euclid(self.tiles.len() as isize) as usize;
        cx.notify();
    }

    fn tiles(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let width = (WIDTH - 2. - EDGE * 2.) / self.tiles.len() as f32;
        div()
            .relative()
            .h(px(TILE))
            .rounded(corner(10.))
            .border_1()
            .border_color(ink.outline_strong)
            .child(
                div()
                    .absolute()
                    .top(px(3.))
                    .bottom(px(3.))
                    .left(glide(
                        "tile",
                        self.tile as f32 * width + 3.,
                        true,
                        window,
                        cx,
                    ))
                    .w(px(width - 8.))
                    .rounded(corner(7.))
                    .bg(ink.overlay)
                    .border_1()
                    .border_color(ink.outline_strong),
            )
            .children(self.tiles.iter().enumerate().map(|(at, what)| {
                let (_, glyph, name) = what.parts();
                v_flex()
                    .id(name)
                    .named(name)
                    .absolute()
                    .left(px(at as f32 * width))
                    .top_0()
                    .w(px(width))
                    .h_full()
                    .gap_2p5()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .text_size(px(12.5))
                    .text_color(if at == self.tile { ink.text } else { ink.muted })
                    .child(icon(glyph, 20.))
                    .child(name)
                    .on_mouse_move(cx.listener(move |this, _, _, cx| {
                        if this.tile != at {
                            this.tile = at;
                            cx.notify();
                        }
                    }))
                    .on_click(cx.listener(move |this, _, _, cx| this.start(at, cx)))
            }))
    }

    fn places(&self, window: &mut Window, cx: &mut Context<Self>) -> Scrolled<Stateful<Div>> {
        let ink = ink(cx);
        let hub = self.hub.read(cx);
        let rows = self.shown.iter().enumerate().map(|(at, &folder)| {
            let path = &self.folders[folder];
            let home = *path == hub.paths.home;
            let picked = at == self.folder;
            h_flex()
                .id(at)
                .absolute()
                .top(px(at as f32 * ROW))
                .left_0()
                .right_0()
                .h(px(ROW))
                .px_3()
                .gap_2p5()
                .cursor_pointer()
                .text_size(px(13.))
                .text_color(if picked { ink.text } else { ink.muted })
                .hover(|style| style.text_color(ink.text))
                .child(
                    if home {
                        Glyph::Named(IconName::House)
                    } else {
                        Glyph::File(folder_icon(path, false))
                    }
                    .mark(14., None),
                )
                .child(if home {
                    "Home folder".to_owned()
                } else {
                    files::name(path)
                })
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(12.))
                        .text_color(ink.faint)
                        .child(hub.beside(path)),
                )
                .when(picked, |this| this.child(icon(IconName::Check, 14.)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.folder = at;
                    cx.notify();
                }))
        });
        let rows = rows.collect::<Vec<_>>();
        div()
            .id("places")
            .h(px(ROW * self.rows(window)))
            .scrolls_by(&self.scroll)
            .child(
                div()
                    .relative()
                    .h(px(ROW * rows.len() as f32))
                    .when(!rows.is_empty(), |this| {
                        this.child(
                            div()
                                .absolute()
                                .left_0()
                                .right_0()
                                .h(px(ROW))
                                .top(glide("place", self.folder as f32 * ROW, true, window, cx))
                                .rounded(corner(7.))
                                .bg(ink.overlay),
                        )
                    })
                    .children(rows),
            )
            .when(self.shown.is_empty(), |this| {
                this.child(
                    div()
                        .p_3()
                        .text_size(px(13.))
                        .text_color(ink.muted)
                        .child("No matching folders"),
                )
            })
    }

    fn who(&self, cx: &mut Context<Self>) -> Option<Div> {
        let ink = ink(cx);
        (self.accounts.len() > 1).then(|| {
            h_flex()
                .gap_1()
                .text_size(px(12.))
                .child(
                    div()
                        .pr_2()
                        .text_color(ink.muted)
                        .child("Claude Code account"),
                )
                .children(self.accounts.iter().enumerate().map(|(at, account)| {
                    let picked = at == self.account;
                    div()
                        .id(("account", at))
                        .px_2()
                        .py_0p5()
                        .rounded(corner(6.))
                        .cursor_pointer()
                        .text_color(if picked { ink.text } else { ink.muted })
                        .when(picked, |this| this.bg(ink.overlay))
                        .hover(|style| style.text_color(ink.text))
                        .child(account.name.clone().unwrap_or_else(|| "Yours".to_owned()))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.account = at;
                            cx.notify();
                        }))
                }))
        })
    }
}

impl Render for Launcher {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = ink(cx);
        let title = |text: &'static str| {
            div()
                .font_family(DISPLAY_FONT)
                .font_semibold()
                .text_size(px(15.))
                .child(text)
        };
        let button = |id: &'static str, glyph, label: &'static str| {
            h_flex()
                .id(id)
                .h(px(ROW))
                .px_3()
                .gap_2p5()
                .rounded(corner(7.))
                .cursor_pointer()
                .text_size(px(13.))
                .text_color(ink.muted)
                .hover(|style| style.bg(ink.raised).text_color(ink.text))
                .child(icon(glyph, 14.))
                .child(label)
        };
        let needs_folder = self.tiles[self.tile] != What::Web;
        v_flex()
            .w(px(WIDTH))
            .p(px(EDGE))
            .gap_4()
            .bg(cx.theme().popover)
            .border_1()
            .border_color(ink.outline_strong)
            .rounded(corner(14.))
            .shadow_lg()
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                match event.keystroke.key.as_str() {
                    "left" => this.turn(-1, cx),
                    "right" => this.turn(1, cx),
                    "up" => this.step(-1, window, cx),
                    "down" => this.step(1, window, cx),
                    "escape" => cx.emit(PaletteEvent::Closed),
                    _ => return,
                }
                cx.stop_propagation();
            }))
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .child(
                h_flex()
                    .justify_between()
                    .child(title("New tab"))
                    .when(self.hub.read(cx).has_no_agent(), |this| {
                        this.child(quiet(12., "No agent is installed yet", cx))
                    }),
            )
            .child(self.tiles(window, cx))
            .child(
                v_flex()
                    .gap_2()
                    .when(!needs_folder, |this| this.opacity(0.35))
                    .child(
                        h_flex().justify_between().child(title("In")).child(
                            div().w(px(150.)).child(
                                Input::new(&self.input)
                                    .small()
                                    .appearance(false)
                                    .prefix(icon(IconName::Search, 12.).text_color(ink.muted)),
                            ),
                        ),
                    )
                    .child(self.places(window, cx))
                    .child(
                        h_flex()
                            .justify_between()
                            .child(
                                button("another-folder", IconName::FolderPlus, CHOOSE_FOLDER)
                                    .on_click(cx.listener(|_, _, _, cx| {
                                        cx.emit(PaletteEvent::Chosen(Act::ChooseFolder));
                                    })),
                            )
                            .when(self.windows_terminal.is_some(), |this| {
                                let on = self.outside(cx).is_some();
                                let glyph = if on {
                                    IconName::Check
                                } else {
                                    IconName::SquareTerminal
                                };
                                this.child(
                                    button("in-windows-terminal", glyph, "In Windows Terminal")
                                        .when(on, |this| this.bg(ink.overlay).text_color(ink.text))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.hub.update(cx, |hub, cx| {
                                                hub.state.in_windows_terminal ^= true;
                                                hub.save_state(cx);
                                            });
                                            cx.notify();
                                        })),
                                )
                            })
                            .child(
                                button("as-workspace", IconName::AppWindow, "Open as a workspace")
                                    .child(
                                        div()
                                            .text_size(px(11.5))
                                            .text_color(ink.faint)
                                            .child("Ctrl+Enter"),
                                    )
                                    .on_click(
                                        cx.listener(|this, _, _, cx| this.open_workspace(cx)),
                                    ),
                            ),
                    ),
            )
            .when(
                self.tiles[self.tile] == What::Agent(Agent::Claude),
                |this| {
                    this.child(
                        h_flex()
                            .gap_2()
                            .child(div().flex_1().child(Input::new(&self.name).small()))
                            .child(
                                button("in-background", IconName::Layers, "Run in the background…")
                                    .on_click(cx.listener(|this, _, _, cx| this.in_background(cx))),
                            ),
                    )
                },
            )
            .child(
                h_flex()
                    .pt_3()
                    .justify_between()
                    .border_t_1()
                    .border_color(ink.outline)
                    .text_size(px(11.5))
                    .text_color(ink.muted)
                    .child("← → Tab type    ↑ ↓ Folder    Enter Open")
                    .children(self.who(cx)),
            )
    }
}
