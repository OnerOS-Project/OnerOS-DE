//! Keys as the shell understands them, after the keyboard layout.

use oneros_core::adjust::Adjust;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Up,
    Down,
    Left,
    Right,
    Tab,
    /// Shift and Tab.
    BackTab,
    PageUp,
    PageDown,
    Home,
    End,
    Enter,
    Escape,
    Backspace,
    Delete,
    /// F1 is 1.
    Function(u8),
    /// A letter or digit together with Control.
    Command(char),
    Character(char),
    /// For the volume or a light.
    Adjust(Adjust),
}

impl Key {
    /// Where there is no text, going back is the same as going left.
    pub fn plain(self) -> Self {
        match self {
            Self::BackTab => Self::Left,
            key => key,
        }
    }
}
