//! Keys that change the volume and the light. The window manager and the lock
//! screen hear them, the panel does what they say.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Adjust {
    Louder,
    Quieter,
    Mute,
    MuteMicrophone,
    Brighter,
    Darker,
    KeysBrighter,
    KeysDarker,
    KeysToggle,
}

/// The symbols that X11 has for these keys. The place in this list is the number
/// in the message to the panel.
pub const KEYS: [(u32, Adjust); 9] = [
    (0x1008_ff13, Adjust::Louder),
    (0x1008_ff11, Adjust::Quieter),
    (0x1008_ff12, Adjust::Mute),
    (0x1008_ffb2, Adjust::MuteMicrophone),
    (0x1008_ff02, Adjust::Brighter),
    (0x1008_ff03, Adjust::Darker),
    (0x1008_ff05, Adjust::KeysBrighter),
    (0x1008_ff06, Adjust::KeysDarker),
    (0x1008_ff04, Adjust::KeysToggle),
];

impl Adjust {
    pub fn number(self) -> u32 {
        let at = KEYS.iter().position(|(_, adjust)| *adjust == self);
        at.unwrap_or(KEYS.len()) as u32
    }

    pub fn from_number(number: u32) -> Option<Self> {
        KEYS.get(number as usize).map(|(_, adjust)| *adjust)
    }

    pub fn from_symbol(symbol: u32) -> Option<Self> {
        let found = KEYS.iter().find(|(key, _)| *key == symbol);
        found.map(|(_, adjust)| *adjust)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_say_the_same_as_keys() {
        for (symbol, adjust) in KEYS {
            assert_eq!(Adjust::from_symbol(symbol), Some(adjust));
            assert_eq!(Adjust::from_number(adjust.number()), Some(adjust));
        }
        assert_eq!(Adjust::from_symbol(0xff0d), None);
        assert_eq!(Adjust::from_number(99), None);
    }
}
