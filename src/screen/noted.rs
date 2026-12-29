use alacritty_terminal::Term;
use alacritty_terminal::event::EventListener;
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::Column;
use alacritty_terminal::term::Config;
use alacritty_terminal::vte::ansi::cursor_icon::CursorIcon;
use alacritty_terminal::vte::ansi::{
    Attr, CharsetIndex, ClearMode, CursorShape, CursorStyle, Handler, Hyperlink, KeyboardModes,
    KeyboardModesApplyBehavior, LineClearMode, Mode, ModifyOtherKeys, NamedPrivateMode,
    PrivateMode, Rgb, ScpCharPath, ScpUpdateMode, StandardCharset, TabulationClearMode,
};

const MOST_TITLES: usize = 4096;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Notes {
    pub region: Option<(usize, Option<usize>)>,
    pub tabs: Vec<bool>,
    pub charset: CharsetIndex,
    pub title: Option<String>,
    pub titles: Vec<Option<String>>,
    pub style: Option<CursorStyle>,
    pub last: Option<char>,
}

pub struct Noted<L: EventListener> {
    pub term: Term<L>,
    pub notes: Notes,
    default_style: CursorStyle,
}

fn tabs(columns: std::ops::Range<usize>) -> impl Iterator<Item = bool> {
    columns.map(|column| column % 8 == 0)
}

impl<L: EventListener> Noted<L> {
    pub fn new(size: &impl Dimensions, config: Config, listener: L) -> Self {
        Self {
            default_style: config.default_cursor_style,
            term: Term::new(config, size, listener),
            notes: Notes {
                tabs: tabs(0..size.columns()).collect(),
                ..Notes::default()
            },
        }
    }

    pub fn configure(&mut self, config: Config) {
        self.default_style = config.default_cursor_style;
        self.term.set_options(config);
    }

    pub fn resize(&mut self, size: impl Dimensions) {
        let columns = size.columns();
        self.notes.region = None;
        self.notes.tabs.truncate(columns);
        self.notes.tabs.extend(tabs(self.term.columns()..columns));
        super::resize(&mut self.term, size);
    }

    fn style(&mut self) -> &mut CursorStyle {
        self.notes.style.get_or_insert(self.default_style)
    }

    fn note_mode(&mut self, mode: PrivateMode, is_on: bool) {
        match mode {
            PrivateMode::Named(NamedPrivateMode::ColumnMode) => self.notes.region = None,
            PrivateMode::Named(NamedPrivateMode::BlinkingCursor) => self.style().blinking = is_on,
            _ => {}
        }
    }
}

macro_rules! pass_on {
    ($($name:ident($($value:ident: $kind:ty),*);)*) => {
        $(fn $name(&mut self, $($value: $kind),*) {
            Handler::$name(&mut self.term, $($value),*);
        })*
    };
}

impl<L: EventListener> Handler for Noted<L> {
    pass_on! {
        goto(line: i32, column: usize);
        goto_line(line: i32);
        goto_col(column: usize);
        insert_blank(count: usize);
        move_up(count: usize);
        move_down(count: usize);
        identify_terminal(intermediate: Option<char>);
        device_status(kind: usize);
        move_forward(count: usize);
        move_backward(count: usize);
        move_down_and_cr(count: usize);
        move_up_and_cr(count: usize);
        put_tab(count: u16);
        backspace();
        carriage_return();
        linefeed();
        bell();
        substitute();
        newline();
        scroll_up(count: usize);
        scroll_down(count: usize);
        insert_blank_lines(count: usize);
        delete_lines(count: usize);
        erase_chars(count: usize);
        delete_chars(count: usize);
        move_backward_tabs(count: u16);
        move_forward_tabs(count: u16);
        save_cursor_position();
        restore_cursor_position();
        clear_line(mode: LineClearMode);
        clear_screen(mode: ClearMode);
        set_tabs(interval: u16);
        reverse_index();
        terminal_attribute(attribute: Attr);
        set_mode(mode: Mode);
        unset_mode(mode: Mode);
        report_mode(mode: Mode);
        set_keypad_application_mode();
        unset_keypad_application_mode();
        configure_charset(index: CharsetIndex, charset: StandardCharset);
        set_color(index: usize, color: Rgb);
        dynamic_color_sequence(prefix: String, index: usize, terminator: &str);
        reset_color(index: usize);
        clipboard_store(clipboard: u8, text: &[u8]);
        clipboard_load(clipboard: u8, terminator: &str);
        decaln();
        text_area_size_pixels();
        text_area_size_chars();
        set_hyperlink(link: Option<Hyperlink>);
        set_mouse_cursor_icon(icon: CursorIcon);
        report_keyboard_mode();
        push_keyboard_mode(mode: KeyboardModes);
        pop_keyboard_modes(count: u16);
        set_keyboard_mode(mode: KeyboardModes, behavior: KeyboardModesApplyBehavior);
        set_modify_other_keys(mode: ModifyOtherKeys);
        report_modify_other_keys();
        set_scp(path: ScpCharPath, update: ScpUpdateMode);
    }

    fn input(&mut self, c: char) {
        self.notes.last = Some(c);
        self.term.input(c);
    }

    fn set_horizontal_tabstop(&mut self) {
        let Column(at) = self.term.grid().cursor.point.column;
        self.notes.tabs[at] = true;
        self.term.set_horizontal_tabstop();
    }

    fn clear_tabs(&mut self, mode: TabulationClearMode) {
        let Column(at) = self.term.grid().cursor.point.column;
        match mode {
            TabulationClearMode::Current => self.notes.tabs[at] = false,
            TabulationClearMode::All => self.notes.tabs.fill(false),
        }
        self.term.clear_tabs(mode);
    }

    fn reset_state(&mut self) {
        self.notes = Notes {
            tabs: tabs(0..self.term.columns()).collect(),
            last: self.notes.last,
            ..Notes::default()
        };
        self.term.reset_state();
    }

    fn set_private_mode(&mut self, mode: PrivateMode) {
        self.note_mode(mode, true);
        self.term.set_private_mode(mode);
    }

    fn unset_private_mode(&mut self, mode: PrivateMode) {
        self.note_mode(mode, false);
        self.term.unset_private_mode(mode);
    }

    fn report_private_mode(&mut self, mode: PrivateMode) {
        if mode == PrivateMode::Named(NamedPrivateMode::BlinkingCursor) {
            self.style();
        }
        self.term.report_private_mode(mode);
    }

    fn set_scrolling_region(&mut self, top: usize, bottom: Option<usize>) {
        if top < bottom.unwrap_or(self.term.screen_lines()) {
            self.notes.region = Some((top, bottom));
        }
        self.term.set_scrolling_region(top, bottom);
    }

    fn set_active_charset(&mut self, index: CharsetIndex) {
        self.notes.charset = index;
        self.term.set_active_charset(index);
    }

    fn set_cursor_style(&mut self, style: Option<CursorStyle>) {
        self.notes.style = style;
        self.term.set_cursor_style(style);
    }

    fn set_cursor_shape(&mut self, shape: CursorShape) {
        self.style().shape = shape;
        self.term.set_cursor_shape(shape);
    }

    fn set_title(&mut self, title: Option<String>) {
        self.notes.title.clone_from(&title);
        self.term.set_title(title);
    }

    fn push_title(&mut self) {
        if self.notes.titles.len() >= MOST_TITLES {
            self.notes.titles.remove(0);
        }
        self.notes.titles.push(self.notes.title.clone());
        self.term.push_title();
    }

    fn pop_title(&mut self) {
        if let Some(title) = self.notes.titles.pop() {
            self.notes.title = title;
        }
        self.term.pop_title();
    }
}
