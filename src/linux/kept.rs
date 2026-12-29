use super::{Back, Launch, TabNote, Terminal};
use crate::keeper::Keeper;
use crate::scripts::Script;
use crate::settings::Settings;
use crate::theme::Ink;
use crate::trusting::Answers;
use alacritty_terminal::event::WindowSize;
use gpui_kit::*;
use std::io;

pub(super) enum Keeping {}

impl Keeping {
    pub fn write(&self, _: &[u8]) {
        match *self {}
    }

    pub fn resize(&self, _: WindowSize) {
        match *self {}
    }

    pub fn is_returning(&self) -> bool {
        match *self {}
    }

    pub fn follow(&mut self, _: &Settings, _: &Ink) {
        match *self {}
    }

    pub fn clear(&self, _: bool) {
        match *self {}
    }

    pub fn stop(&self) {
        match *self {}
    }

    pub fn end(&self) {
        match *self {}
    }

    pub fn let_go(&self) {
        match *self {}
    }
}

pub fn left_behind(keeper: &Keeper) -> Vec<fn() -> Vec<Back>> {
    match *keeper {}
}

pub fn holds(keeper: &Keeper, _: &str) -> io::Result<bool> {
    match *keeper {}
}

pub fn has_arrived(keeper: &Keeper, _: &str, _: &str) -> bool {
    match *keeper {}
}

impl Terminal {
    pub fn open_kept(
        keeper: &Keeper,
        _: Launch,
        _: Option<Script>,
        _: TabNote,
        _: Option<Answers>,
        _: &Settings,
        _: &mut App,
    ) -> io::Result<Entity<Self>> {
        match *keeper {}
    }

    pub fn come_back(keeper: &Keeper, _: Back, _: &Settings, _: &mut App) -> Entity<Self> {
        match *keeper {}
    }

    pub(super) fn note(&self) {}

    pub fn know(&self, _: TabNote) {}

    pub fn kept_id(&self) -> Option<&str> {
        None
    }

    pub fn ended_away(&self) -> bool {
        false
    }

    pub fn is_lost(&self) -> bool {
        false
    }

    pub fn is_silent(&self) -> bool {
        false
    }

    pub fn is_withheld(&self) -> bool {
        false
    }

    pub fn load(&self) {}

    pub fn ask_again(&self) {}

    pub fn ask_to_stop(&self) {}
}
