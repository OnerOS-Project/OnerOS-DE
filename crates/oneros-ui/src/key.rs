//! Keys as the shell understands them, after the keyboard layout.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Up,
    Down,
    Left,
    Right,
    Tab,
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
}
