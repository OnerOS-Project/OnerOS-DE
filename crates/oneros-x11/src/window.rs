//! Windows and popups of the shell, and what is typed into them.

use oneros_core::adjust::Adjust;
use oneros_draw::Pixmap;
use oneros_ui::Key;
use x11rb::connection::Connection as _;
use x11rb::protocol::xproto::*;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;
use xkeysym::Keysym;

use crate::{Area, Result, round_corners, upload};

/// The area of a picture, from its own corner.
pub fn whole(picture: &Pixmap) -> Area {
    Area {
        x: 0,
        y: 0,
        width: picture.width(),
        height: picture.height(),
    }
}

/// Create a window that is not shown yet. Its place is set later. The window
/// manager leaves popups alone.
pub fn create_window(
    conn: &RustConnection,
    parent: Window,
    class: &str,
    events: EventMask,
    popup: bool,
) -> Result<Window> {
    let window = conn.generate_id()?;
    let aux = CreateWindowAux::new()
        .event_mask(events)
        .override_redirect(u32::from(popup))
        // Keeps the content on the server when the window is not resized.
        .bit_gravity(Gravity::NORTH_WEST);
    let (depth, kind) = (x11rb::COPY_DEPTH_FROM_PARENT, WindowClass::INPUT_OUTPUT);
    conn.create_window(depth, window, parent, 0, 0, 1, 1, 0, kind, 0, &aux)?;
    set_class(conn, window, class)?;
    Ok(window)
}

pub fn set_class(conn: &RustConnection, window: Window, class: &str) -> Result<()> {
    let (name, string) = (AtomEnum::WM_CLASS, AtomEnum::STRING);
    let value = format!("{class}\0{class}\0");
    conn.change_property8(PropMode::REPLACE, window, name, string, value.as_bytes())?;
    Ok(())
}

pub fn place(conn: &RustConnection, window: Window, area: Area) -> Result<()> {
    let place = ConfigureWindowAux::new()
        .x(area.x)
        .y(area.y)
        .width(area.width)
        .height(area.height);
    conn.configure_window(window, &place)?;
    Ok(())
}

/// Give a window its picture as the background, which the server then draws
/// without asking us.
pub fn keep_picture(
    conn: &RustConnection,
    window: Window,
    gc: Gcontext,
    picture: &Pixmap,
) -> Result<()> {
    let pixmap = conn.generate_id()?;
    let (width, height) = (picture.width() as u16, picture.height() as u16);
    conn.create_pixmap(24, pixmap, window, width, height)?;
    upload(conn, pixmap, gc, picture, whole(picture))?;
    let aux = ChangeWindowAttributesAux::new().background_pixmap(pixmap);
    conn.change_window_attributes(window, &aux)?;
    // The server keeps it as long as the window needs it.
    conn.free_pixmap(pixmap)?;
    Ok(())
}

/// Open a popup that shows its picture from the first moment: the server has it
/// as the background before the window appears. `radius` is in device pixels.
pub fn show_popup(
    conn: &RustConnection,
    (root, gc): (Window, Gcontext),
    class: &str,
    events: EventMask,
    area: Area,
    picture: &Pixmap,
    radius: i32,
) -> Result<Window> {
    let window = create_window(conn, root, class, events, true)?;
    place(conn, window, area)?;
    let size = (area.width as i32, area.height as i32);
    round_corners(conn, window, size, radius)?;
    keep_picture(conn, window, gc, picture)?;
    conn.map_window(window)?;
    Ok(window)
}

/// Take keyboard and pointer. With `own`, events in our own windows still arrive
/// there; all others arrive at `window`. Returns whether we have both.
pub fn grab(conn: &RustConnection, window: Window, own: bool) -> Result<bool> {
    let (now, free) = (x11rb::CURRENT_TIME, GrabMode::ASYNC);
    let events = EventMask::BUTTON_PRESS | EventMask::BUTTON_RELEASE | EventMask::POINTER_MOTION;
    let none = x11rb::NONE;
    let keyboard = conn.grab_keyboard(false, window, now, free, free)?;
    let pointer = conn.grab_pointer(own, window, events, free, free, none, none, now)?;
    let (keyboard, pointer) = (keyboard.reply()?.status, pointer.reply()?.status);
    Ok(keyboard == GrabStatus::SUCCESS && pointer == GrabStatus::SUCCESS)
}

pub fn ungrab(conn: &RustConnection) -> Result<()> {
    conn.ungrab_keyboard(x11rb::CURRENT_TIME)?;
    conn.ungrab_pointer(x11rb::CURRENT_TIME)?;
    Ok(())
}

/// What a key press means on the current layout.
/// The digit of a key, whether it needs Shift or not.
pub fn read_digit(conn: &RustConnection, e: &KeyPressEvent) -> Result<Option<u32>> {
    let map = conn.get_keyboard_mapping(e.detail, 1)?.reply()?;
    let digit = |symbol: &u32| char::from_u32(*symbol).and_then(|c| c.to_digit(10));
    Ok(map.keysyms.iter().take(2).find_map(digit))
}

pub fn read_key(conn: &RustConnection, e: &KeyPressEvent) -> Result<Option<Key>> {
    let map = conn.get_keyboard_mapping(e.detail, 1)?.reply()?;
    let state = u16::from(e.state);
    let shift = usize::from(state & u16::from(ModMask::SHIFT) != 0);
    let level3 = usize::from(state & u16::from(ModMask::M5) != 0);
    let group = usize::from(state >> 13 & 1);
    // Groups 1 and 2 with two levels each, then the levels reached by AltGr.
    let columns = [2 * group + 4 * level3 + shift, 2 * group + shift, shift, 0];
    let Some(symbol) = columns
        .into_iter()
        .filter_map(|column| map.keysyms.get(column).copied())
        .find(|symbol| *symbol != x11rb::NO_SYMBOL)
    else {
        return Ok(None);
    };
    let commands = u16::from(ModMask::CONTROL | ModMask::M1 | ModMask::M4);
    Ok(match Keysym::from(symbol) {
        Keysym::Up => Some(Key::Up),
        Keysym::Down => Some(Key::Down),
        Keysym::Left => Some(Key::Left),
        Keysym::Right => Some(Key::Right),
        Keysym::Tab => Some(Key::Tab),
        Keysym::ISO_Left_Tab => Some(Key::BackTab),
        Keysym::Prior => Some(Key::PageUp),
        Keysym::Next => Some(Key::PageDown),
        Keysym::Home => Some(Key::Home),
        Keysym::End => Some(Key::End),
        Keysym::Return | Keysym::KP_Enter => Some(Key::Enter),
        Keysym::Escape => Some(Key::Escape),
        Keysym::BackSpace => Some(Key::Backspace),
        Keysym::Delete => Some(Key::Delete),
        symbol if let Some(adjust) = Adjust::from_symbol(symbol.raw()) => Some(Key::Adjust(adjust)),
        symbol if (Keysym::F1..=Keysym::F12).contains(&symbol) => {
            Some(Key::Function((symbol.raw() - Keysym::F1.raw()) as u8 + 1))
        }
        symbol if state & commands == u16::from(ModMask::CONTROL) => {
            let letter = symbol.key_char().filter(char::is_ascii_alphanumeric);
            letter.map(|c| Key::Command(c.to_ascii_lowercase()))
        }
        _ if state & commands != 0 => None,
        symbol => symbol.key_char().map(Key::Character),
    })
}
