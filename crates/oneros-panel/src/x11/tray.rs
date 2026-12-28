//! Icons of other programs in the panel, and the menus that belong to them.

use std::rc::Rc;
use std::time::Duration;

use oneros_draw::Pixmap;
use oneros_icons::Face;
use oneros_ui::look::SOFT;
use x11rb::protocol::xproto::*;

use super::{Instant, Result, Shell, context};
use crate::menu::Action;
use crate::tray::{self, Choice, News, Shown, Tray, Word};
use crate::view::Spot;

/// A menu that comes later than this would surprise.
const PATIENCE: Duration = Duration::from_secs(2);
/// What programs expect for one step of a wheel.
const STEP: i32 = 120;

/// The tray, as the shell knows it.
#[derive(Default)]
pub(super) struct Corner {
    pub(super) line: Option<Tray>,
    icons: Vec<Shown>,
    /// Whose menu was asked for, when, and where it belongs.
    asked: Option<(u32, Instant, i16)>,
    /// The menu on display.
    menu: Option<(u32, i16, Vec<Choice>)>,
}

/// Icons made for any background are black. They get the colour of ours.
fn tinted(picture: &Pixmap) -> Option<Pixmap> {
    let mut picture = picture.clone();
    let color = [SOFT.r, SOFT.g, SOFT.b];
    for pixel in picture.data_mut().as_chunks_mut::<4>().0 {
        let alpha = u16::from(pixel[3]);
        for (part, full) in pixel.iter_mut().zip(color) {
            *part = (u16::from(full) * alpha / 255) as u8;
        }
    }
    Some(picture)
}

/// The entries inside the one with this number; 0 is the menu itself.
fn inside(list: &[Choice], id: i32) -> Option<&[Choice]> {
    if id == 0 {
        return Some(list);
    }
    list.iter().find_map(|one| {
        if one.id == id && !one.inside.is_empty() {
            Some(one.inside.as_slice())
        } else {
            inside(&one.inside, id)
        }
    })
}

/// The number of the entry that holds this one.
fn above(list: &[Choice], id: i32, holder: i32) -> Option<i32> {
    list.iter().find_map(|one| {
        if one.id == id {
            Some(holder)
        } else {
            above(&one.inside, id, one.id)
        }
    })
}

impl Shell {
    pub(super) fn listen_to_tray(&mut self) {
        match tray::listen() {
            Ok(line) => self.tray.line = Some(line),
            Err(error) => oneros_core::note!("oneros-panel: icons of programs: {error}"),
        }
    }

    pub(super) fn read_tray(&mut self) -> Result<()> {
        let Some(line) = &self.tray.line else {
            return Ok(());
        };
        let (news, more) = line.news();
        if !more {
            self.tray.line = None;
        }
        let mut icons = (!more).then(Vec::new);
        for news in news {
            match news {
                News::Icons(list) if more => icons = Some(list),
                News::Icons(_) => {}
                News::Menu(key, list) => {
                    let now = Instant::now();
                    if let Some((_, _, x)) = self
                        .tray
                        .asked
                        .take_if(|(asked, since, _)| *asked == key && now - *since < PATIENCE)
                        && self.popup.is_none()
                    {
                        self.tray.menu = Some((key, x, list));
                        self.open_tray(0, 0)?;
                    }
                }
            }
        }
        if let Some(icons) = icons {
            self.tray.icons = icons;
            self.show_tray()?;
        }
        Ok(())
    }

    fn tray_face(&self, icon: &Shown) -> Face {
        let side = self.pixels(18.0);
        let named = icon.icon.as_deref().and_then(|name| {
            let picture = self.apps.shelf.get(name, side)?;
            let plain = name.trim_end_matches(".svg").ends_with("-symbolic");
            match plain.then(|| tinted(&picture)).flatten() {
                Some(tinted) => Some(Rc::new(tinted)),
                None => Some(picture),
            }
        });
        let own = || icon.picture.as_deref().map(|own| Rc::new(own.clone()));
        let picture = named.or_else(own);
        picture.map_or_else(|| Face::letter(&icon.title), Face::Picture)
    }

    /// Show them in every panel.
    pub(super) fn show_tray(&mut self) -> Result<()> {
        let faces = |icon: &Shown| (self.tray_face(icon), icon.urgent);
        let faces: Vec<(Face, bool)> = self.tray.icons.iter().map(faces).collect();
        self.on_all(|shell| {
            let span = shell.view.set_tray(&mut shell.fonts, faces.clone());
            span.map_or(Ok(()), |span| shell.show_panel(span))
        })
    }

    pub(super) fn tray_click(&mut self, spot: Spot, e: &ButtonPressEvent) -> Result<()> {
        let at = match spot {
            Spot::Icon(at) => at,
            Spot::More(first) => {
                if matches!(e.detail, 1 | 3) {
                    let rest = self.tray.icons.iter().skip(first);
                    let entry = |icon: &Shown| {
                        let icon_entry = Action::UseTray(icon.key);
                        context::Entry::plain(icon.title.clone(), icon_entry)
                    };
                    let entries = rest.map(entry).collect();
                    let y = self.space_below().1 as i16;
                    self.open_entries(vec![entries], e.root_x, y)?;
                }
                return Ok(());
            }
        };
        let Some(key) = self.tray.icons.get(at).map(|icon| icon.key) else {
            return Ok(());
        };
        let place = (e.root_x.into(), e.root_y.into());
        let word = match e.detail {
            1 => Word::Use(key, place),
            2 => Word::UseOther(key, place),
            3 => Word::Menu(key, place),
            4 => Word::Scroll(key, STEP),
            5 => Word::Scroll(key, -STEP),
            _ => return Ok(()),
        };
        self.ask_tray(word, key, e.root_x);
        Ok(())
    }

    fn ask_tray(&mut self, word: Word, key: u32, x: i16) {
        if matches!(word, Word::Use(..) | Word::Menu(..)) {
            // A menu may be the answer.
            self.tray.asked = Some((key, Instant::now(), x));
        }
        if let Some(line) = &self.tray.line {
            line.tell(word);
        }
    }

    /// One of those that had no room in the panel.
    pub(super) fn use_tray(&mut self, key: u32) -> Result<()> {
        let x = self.popup.as_ref().map_or(0, |popup| popup.area.x) as i16;
        self.close_menu()?;
        let y = self.space_below().1;
        self.ask_tray(Word::Use(key, (x.into(), y)), key, x);
        Ok(())
    }

    /// Show the menu, or what is inside one of its entries, from this place in the
    /// list on.
    pub(super) fn open_tray(&mut self, id: i32, from: usize) -> Result<()> {
        self.close_menu()?;
        let ((_, room), top) = self.space_below();
        let Some((_, x, menu)) = &self.tray.menu else {
            return Ok(());
        };
        let Some(list) = inside(menu, id) else {
            return Ok(());
        };
        let back = if from > 0 {
            Some(Action::OpenTray(id, 0))
        } else {
            above(menu, id, 0).map(|above| Action::OpenTray(above, 0))
        };
        let entries = context::of_program(list, (id, from), back, room);
        self.open_entries(entries, *x, top as i16)
    }

    pub(super) fn choose_tray(&mut self, id: i32) -> Result<()> {
        self.close_menu()?;
        if let (Some((key, ..)), Some(line)) = (self.tray.menu.take(), &self.tray.line) {
            line.tell(Word::Choose(key, id));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entries_know_their_way_back() {
        let one = |id, inside| Choice {
            id,
            inside,
            ..Choice::default()
        };
        let menu = [one(1, vec![]), one(2, vec![one(3, vec![one(4, vec![])])])];
        assert_eq!(inside(&menu, 0).unwrap().len(), 2);
        assert_eq!(inside(&menu, 3).unwrap()[0].id, 4);
        assert!(inside(&menu, 1).is_none() && inside(&menu, 9).is_none());
        assert_eq!(above(&menu, 3, 0), Some(2));
        assert_eq!(above(&menu, 2, 0), Some(0));
        assert_eq!(above(&menu, 0, 0), None);
    }

    #[test]
    fn plain_icons_get_our_colour() {
        let mut picture = Pixmap::new(1, 2).unwrap();
        picture.data_mut()[3] = 255;
        let tinted = tinted(&picture).unwrap();
        assert_eq!(tinted.data()[..4], [SOFT.r, SOFT.g, SOFT.b, 255]);
        assert_eq!(tinted.data()[4..], [0; 4]);
    }
}
