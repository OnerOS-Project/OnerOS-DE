//! What an application with a window of its own is made of, whatever display
//! server it runs on.

use std::os::fd::BorrowedFd;
use std::path::PathBuf;
use std::time::Instant;

use oneros_core::appearance::Appearance;
use oneros_draw::{Fonts, Painter};

use crate::{Key, Look};

/// Keys that were down during a click or another key.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Held {
    pub control: bool,
    pub shift: bool,
    pub alt: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Main,
    Menu,
    /// At the side of many mice.
    Back,
    Forward,
}

/// Something to keep for other places and programs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Clip {
    Text(String),
    Files { paths: Vec<PathBuf>, cut: bool },
}

/// Places are in logical pixels.
#[derive(Clone, Debug, PartialEq)]
pub enum Input {
    Key(Key, Held),
    Press {
        at: (f32, f32),
        button: Button,
        twice: bool,
        held: Held,
    },
    Release,
    /// The pointer moved, or left the window.
    Point(Option<(f32, f32)>),
    Scroll {
        at: (f32, f32),
        down: bool,
    },
    /// The answer to [`Request::Paste`].
    Pasted(Clip),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    Copy(Clip),
    Paste,
    Close,
}

/// What the pointer looks like.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Pointer {
    #[default]
    Arrow,
    /// Something can be moved to the left and right.
    Sideways,
}

pub trait App {
    /// Shown by the window manager. Read after every change.
    fn title(&self) -> String;

    fn resized(&mut self, size: (f32, f32));

    /// The settings of the look, at the start and after every change.
    fn styled(&mut self, _appearance: &Appearance) {}

    /// The window is minimized or on another workspace, or comes back.
    fn shown(&mut self, _shown: bool) {}

    /// Returns whether to draw.
    fn input(&mut self, input: Input, requests: &mut Vec<Request>) -> bool;

    /// What the pointer looks like where it is now. Read after every input.
    fn pointer(&self) -> Pointer {
        Pointer::Arrow
    }

    fn draw(&mut self, painter: &mut Painter, fonts: &mut Fonts, look: &Look);

    /// What else can wake this application.
    fn sources(&self) -> Vec<BorrowedFd<'_>> {
        Vec::new()
    }

    fn deadline(&self) -> Option<Instant> {
        None
    }

    /// A source is ready, or the deadline has passed. Returns whether to draw.
    fn wake(&mut self) -> bool {
        false
    }

    /// Nothing is left to do, and the window may go. Looked at after [`App::wake`].
    fn done(&self) -> bool {
        false
    }

    /// The user closes the window. Returns whether it may go.
    fn may_close(&mut self) -> bool {
        true
    }
}
