//! Selecting, copying and pasting in fields, the same in every window: with the
//! pointer, the usual keys, and a menu after a click with the second button or
//! a long press.

use std::time::{Duration, Instant};

use oneros_draw::{Fonts, Icon, Painter};

use crate::look::Look;
use crate::parts::Popup;
use crate::{Button, Clip, Held, Input, Key, Request, Text};

/// How long and how still a press has to be to open the menu.
const LONG: Duration = Duration::from_millis(550);
const STILL: f32 = 6.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edit {
    Cut,
    Copy,
    Paste,
    All,
}

/// What became of an input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// It was not for a field.
    Ignored,
    /// Nothing else may use it, and nothing has to be drawn.
    Taken,
    Redraw,
    /// The text is another one now. It has to be drawn too.
    Edited,
}

/// The menu of a field, and the press that may become one.
#[derive(Debug, Default)]
pub struct Editing {
    menu: Option<Popup<Edit>>,
    press: Option<(Instant, (f32, f32))>,
}

/// A window or popup with fields. It passes on its input with [`Fields::edit`]
/// before it looks at it, and draws its [`Editing`] over everything else.
pub trait Fields {
    fn editing(&mut self) -> &mut Editing;

    /// Logical size of the window.
    fn room(&self) -> (f32, f32);

    /// The field at a place, if it can be used now. It gets the keyboard.
    fn field_at(&mut self, at: (f32, f32)) -> Option<&mut Text>;

    /// The field that is typed into.
    fn field(&mut self) -> Option<&mut Text>;

    /// Whether keys that mark or remove text are always for the field. Windows
    /// that use them for something else decide themselves.
    fn is_mostly_text(&self) -> bool {
        false
    }

    /// What was asked with [`Request::Paste`] still comes as [`Input::Pasted`],
    /// which is not looked at here.
    fn edit(&mut self, input: &Input, requests: &mut Vec<Request>) -> Outcome {
        let mut editing = std::mem::take(self.editing());
        let outcome = editing.input(self, input, requests);
        *self.editing() = editing;
        outcome
    }

    /// Open the menu once the press was long enough. Returns whether to draw.
    fn hold(&mut self) -> bool {
        let editing = self.editing();
        if editing.press.is_none_or(|press| press.0 > Instant::now()) {
            return false;
        }
        let Some((_, at)) = editing.press.take() else {
            return false;
        };
        let room = self.room();
        let Some(text) = self.field_at(at) else {
            return false;
        };
        text.release();
        let menu = menu(at, room, text);
        self.editing().menu = Some(menu);
        true
    }
}

fn menu(at: (f32, f32), room: (f32, f32), text: &Text) -> Popup<Edit> {
    let marked = text.selected().is_some();
    let items = [
        (Icon::Cut, "Wytnij", Edit::Cut, marked),
        (Icon::Copy, "Kopiuj", Edit::Copy, marked),
        (Icon::Paste, "Wklej", Edit::Paste, true),
        (Icon::Text, "Zaznacz wszystko", Edit::All, !text.is_empty()),
    ];
    let missing = items.map(|item| !item.3).to_vec();
    let items = items.map(|(icon, name, edit, _)| (icon, name.to_owned(), edit));
    Popup::new(at, room, items.to_vec()).with_missing(missing)
}

fn marks(key: Key, held: Held) -> bool {
    match key {
        Key::Left | Key::Right | Key::Home | Key::End => held.shift || held.control,
        Key::Backspace => held.control,
        Key::Delete | Key::Command('a' | 'u') => true,
        _ => false,
    }
}

fn act(text: &mut Text, edit: Edit, requests: &mut Vec<Request>) -> Outcome {
    match edit {
        Edit::Cut | Edit::Copy => {
            let Some(selected) = text.selected() else {
                return Outcome::Redraw;
            };
            requests.push(Request::Copy(Clip::Text(selected.to_owned())));
            if edit == Edit::Cut {
                text.insert("");
                return Outcome::Edited;
            }
        }
        Edit::Paste => requests.push(Request::Paste),
        Edit::All => text.select_all(),
    }
    Outcome::Redraw
}

impl Editing {
    /// When to call [`Fields::hold`].
    pub fn deadline(&self) -> Option<Instant> {
        self.press.map(|press| press.0)
    }

    /// A press that made a field appear may also become a long one.
    pub fn press(&mut self, at: (f32, f32)) {
        self.press = Some((Instant::now() + LONG, at));
    }

    pub fn is_open(&self) -> bool {
        self.menu.is_some()
    }

    pub fn draw(&self, painter: &mut Painter, fonts: &mut Fonts, look: &Look) {
        if let Some(menu) = &self.menu {
            menu.draw(painter, fonts, look);
        }
    }

    fn input<F: Fields + ?Sized>(
        &mut self,
        fields: &mut F,
        input: &Input,
        requests: &mut Vec<Request>,
    ) -> Outcome {
        if self.menu.is_some() {
            return self.choose(fields, input, requests);
        }
        match *input {
            Input::Press {
                at,
                button: Button::Menu,
                ..
            } => {
                let room = fields.room();
                let Some(text) = fields.field_at(at) else {
                    return Outcome::Ignored;
                };
                if text.selected().is_none() {
                    text.press(at.0, false, false);
                    text.release();
                }
                self.menu = Some(menu(at, room, text));
                Outcome::Redraw
            }
            Input::Press {
                at,
                button: Button::Main,
                twice,
                held,
            } => {
                let Some(text) = fields.field_at(at) else {
                    return Outcome::Ignored;
                };
                // A long press on what is selected keeps the selection.
                self.press(at);
                text.press(at.0, twice, held.shift);
                Outcome::Redraw
            }
            Input::Point(Some(at)) => {
                let moved = |press: &(Instant, (f32, f32))| {
                    let from = press.1;
                    (at.0 - from.0).abs().max((at.1 - from.1).abs()) > STILL
                };
                self.press = self.press.filter(|press| !moved(press));
                // Within a press that may be a long one, a hand trembles.
                let still = self.press.is_some();
                let text = fields.field().filter(|_| !still);
                if text.is_some_and(|text| text.drag(at.0)) {
                    Outcome::Redraw
                } else {
                    Outcome::Ignored
                }
            }
            Input::Release => {
                self.press = None;
                if let Some(text) = fields.field() {
                    text.release();
                }
                Outcome::Ignored
            }
            Input::Key(key, held) if fields.is_mostly_text() && marks(key, held) => {
                match fields.field().and_then(|text| text.typed(key, held)) {
                    Some(true) => Outcome::Edited,
                    Some(false) => Outcome::Redraw,
                    None => Outcome::Ignored,
                }
            }
            Input::Key(Key::Command(letter), _) => {
                let edit = match letter {
                    'c' => Edit::Copy,
                    'x' => Edit::Cut,
                    'v' => Edit::Paste,
                    _ => return Outcome::Ignored,
                };
                match fields.field() {
                    // Without a selection these keys may mean something else.
                    Some(text) if edit == Edit::Paste || text.selected().is_some() => {
                        act(text, edit, requests)
                    }
                    _ => Outcome::Ignored,
                }
            }
            _ => Outcome::Ignored,
        }
    }

    /// Nothing else gets any input while the menu is open.
    fn choose<F: Fields + ?Sized>(
        &mut self,
        fields: &mut F,
        input: &Input,
        requests: &mut Vec<Request>,
    ) -> Outcome {
        let Some(menu) = &mut self.menu else {
            return Outcome::Ignored;
        };
        let edit = match *input {
            Input::Point(Some((x, y))) => {
                return if menu.point(x, y) {
                    Outcome::Redraw
                } else {
                    Outcome::Taken
                };
            }
            Input::Point(None) | Input::Release | Input::Scroll { .. } => return Outcome::Taken,
            Input::Pasted(_) => return Outcome::Ignored,
            Input::Press { at: (x, y), .. } => match menu.at(x, y) {
                // On an entry that cannot be used now.
                None if menu.has(x, y) => return Outcome::Taken,
                edit => edit,
            },
            Input::Key(Key::Escape, _) => None,
            Input::Key(key, _) => match menu.key(key) {
                None => return Outcome::Redraw,
                edit => edit,
            },
        };
        self.menu = None;
        match (edit, fields.field()) {
            (Some(edit), Some(text)) => act(text, edit, requests),
            _ => Outcome::Redraw,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Window {
        text: Text,
        editing: Editing,
    }

    impl Fields for Window {
        fn editing(&mut self) -> &mut Editing {
            &mut self.editing
        }

        fn room(&self) -> (f32, f32) {
            (400.0, 300.0)
        }

        fn field_at(&mut self, at: (f32, f32)) -> Option<&mut Text> {
            (at.1 < 40.0).then_some(&mut self.text)
        }

        fn field(&mut self) -> Option<&mut Text> {
            Some(&mut self.text)
        }
    }

    fn press(at: (f32, f32), button: Button) -> Input {
        Input::Press {
            at,
            button,
            twice: false,
            held: Held::default(),
        }
    }

    fn row(at: usize) -> Input {
        press((30.0, 20.0 + 6.0 + 34.0 * (at as f32 + 0.5)), Button::Main)
    }

    #[test]
    fn the_menu_copies_cuts_and_pastes() {
        let (mut window, mut requests) = (Window::default(), Vec::new());
        window.text = Text::new("ala ma kota");
        let menu = press((20.0, 20.0), Button::Menu);
        assert_eq!(window.edit(&menu, &mut requests), Outcome::Redraw);
        // Nothing is selected yet, so there is nothing to cut.
        assert_eq!(window.edit(&row(0), &mut requests), Outcome::Taken);
        assert!(window.editing.is_open());
        assert_eq!(window.edit(&row(3), &mut requests), Outcome::Redraw);
        assert_eq!(window.text.selected(), Some("ala ma kota"));
        window.edit(&menu, &mut requests);
        assert_eq!(window.edit(&row(0), &mut requests), Outcome::Edited);
        window.edit(&menu, &mut requests);
        window.edit(&row(2), &mut requests);
        let text = Clip::Text("ala ma kota".to_owned());
        assert_eq!(requests, [Request::Copy(text), Request::Paste]);
        assert!(window.text.is_empty() && !window.editing.is_open());
    }

    #[test]
    fn a_long_press_opens_the_menu_unless_it_moves() {
        let (mut window, mut requests) = (Window::default(), Vec::new());
        window.edit(&press((20.0, 20.0), Button::Main), &mut requests);
        assert!(window.editing.deadline().is_some() && !window.hold());
        window.edit(&Input::Point(Some((22.0, 21.0))), &mut requests);
        assert!(window.editing.deadline().is_some());
        window.editing.press = Some((Instant::now(), (20.0, 20.0)));
        assert!(window.hold() && window.editing.is_open());
        // The release that follows does not choose anything.
        assert_eq!(window.edit(&Input::Release, &mut requests), Outcome::Taken);
        let escape = Input::Key(Key::Escape, Held::default());
        assert_eq!(window.edit(&escape, &mut requests), Outcome::Redraw);
        window.edit(&press((20.0, 20.0), Button::Main), &mut requests);
        window.edit(&Input::Point(Some((60.0, 20.0))), &mut requests);
        assert_eq!(window.editing.deadline(), None);
    }

    #[test]
    fn keys_without_a_selection_are_for_the_window() {
        let (mut window, mut requests) = (Window::default(), Vec::new());
        let key = |letter| Input::Key(Key::Command(letter), Held::default());
        assert_eq!(window.edit(&key('c'), &mut requests), Outcome::Ignored);
        assert_eq!(window.edit(&key('v'), &mut requests), Outcome::Redraw);
        let elsewhere = press((20.0, 100.0), Button::Menu);
        assert_eq!(window.edit(&elsewhere, &mut requests), Outcome::Ignored);
        window.text = Text::new("a");
        window.text.select_all();
        assert_eq!(window.edit(&key('x'), &mut requests), Outcome::Edited);
    }
}
