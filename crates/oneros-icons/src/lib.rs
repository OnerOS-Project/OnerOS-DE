//! Icons from the installed icon themes, and what stands for an application.

mod face;
mod shelf;
mod theme;

pub use face::Face;
pub use shelf::{Shelf, file_names, place_names};
pub use theme::{Pictures, Theme, themes};
