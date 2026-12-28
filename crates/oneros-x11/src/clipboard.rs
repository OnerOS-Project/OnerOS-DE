//! The clipboard of X11 (ICCCM 2): whoever copied something hands it out until
//! another program copies.

use std::path::PathBuf;

use oneros_core::folders::{from_uri, to_uri};
use oneros_ui::Clip;
use x11rb::connection::{Connection as _, RequestConnection as _};
use x11rb::protocol::xproto::*;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

use crate::Result;

x11rb::atom_manager! {
    Atoms: AtomsCookie {
        CLIPBOARD,
        TARGETS,
        UTF8_STRING,
        // The same text under other names.
        PLAIN: b"text/plain;charset=utf-8",
        URIS: b"text/uri-list",
        // Files, and whether they were cut, as most file managers write it.
        GNOME: b"x-special/gnome-copied-files",
        // What KDE writes beside `text/uri-list`: "1" for files that were cut.
        KDE_CUT: b"application/x-kde-cutselection",
        _ONEROS_CLIP,
    }
}

/// Larger answers would have to come in pieces, which we neither do nor ask for.
const LARGEST: usize = 200 * 1024;

pub struct Clipboard {
    window: Window,
    atoms: Atoms,
    ours: Option<Clip>,
    /// Files are asked for first, in both ways, then text.
    asked: Option<Atom>,
}

fn write_uris(paths: &[PathBuf], end: &str) -> String {
    let uris: Vec<String> = paths.iter().map(|path| to_uri(path)).collect();
    uris.join(end)
}

/// `cut` or `copy`, then one address in each line.
fn read_files(text: &str) -> Option<Clip> {
    let mut lines = text.lines();
    let cut = match lines.next()? {
        "cut" => true,
        "copy" => false,
        _ => return None,
    };
    let paths: Vec<PathBuf> = lines.filter_map(from_uri).collect();
    (!paths.is_empty()).then_some(Clip::Files { paths, cut })
}

/// Addresses of files, one in each line, as every other program writes it. What
/// is no file, such as the address of a page, counts as text.
fn read_uris(text: &str) -> Option<Clip> {
    let lines = text.lines().filter(|line| !line.starts_with('#'));
    let paths: Option<Vec<PathBuf>> = lines.map(from_uri).collect();
    paths
        .filter(|paths| !paths.is_empty())
        .map(|paths| Clip::Files { paths, cut: false })
}

impl Clipboard {
    pub fn new(conn: &RustConnection, window: Window) -> Result<Self> {
        Ok(Self {
            window,
            atoms: Atoms::new(conn)?.reply()?,
            ours: None,
            asked: None,
        })
    }

    /// The window that events of the clipboard are for.
    pub fn window(&self) -> Window {
        self.window
    }

    pub fn keep(&mut self, conn: &RustConnection, clip: Clip) -> Result<()> {
        self.ours = Some(clip);
        conn.set_selection_owner(self.window, self.atoms.CLIPBOARD, x11rb::CURRENT_TIME)?;
        Ok(())
    }

    /// Returns what we have ourselves; another program answers later.
    pub fn ask(&mut self, conn: &RustConnection) -> Result<Option<Clip>> {
        if self.ours.is_some() {
            return Ok(self.ours.clone());
        }
        self.convert(conn, self.atoms.GNOME)?;
        Ok(None)
    }

    fn convert(&mut self, conn: &RustConnection, target: Atom) -> Result<()> {
        self.asked = Some(target);
        let (from, to) = (self.atoms.CLIPBOARD, self.atoms._ONEROS_CLIP);
        conn.convert_selection(self.window, from, target, to, x11rb::CURRENT_TIME)?;
        Ok(())
    }

    /// Another program copied something.
    pub fn lost(&mut self) {
        self.ours = None;
    }

    /// The other program has answered.
    pub fn answered(
        &mut self,
        conn: &RustConnection,
        e: &SelectionNotifyEvent,
    ) -> Result<Option<Clip>> {
        let Some(asked) = self.asked.take() else {
            return Ok(None);
        };
        if e.property != x11rb::NONE {
            let length = LARGEST as u32 / 4;
            let any = AtomEnum::ANY;
            let reply = conn
                .get_property(true, self.window, e.property, any, 0, length)?
                .reply()?;
            let text = String::from_utf8(reply.value).unwrap_or_default();
            if reply.bytes_after == 0 && reply.format == 8 {
                let clip = if asked == self.atoms.GNOME {
                    read_files(&text)
                } else if asked == self.atoms.URIS {
                    read_uris(&text)
                } else {
                    (!text.is_empty()).then_some(Clip::Text(text))
                };
                if clip.is_some() {
                    return Ok(clip);
                }
            }
        }
        if asked == self.atoms.GNOME {
            self.convert(conn, self.atoms.URIS)?;
        } else if asked == self.atoms.URIS {
            self.convert(conn, self.atoms.UTF8_STRING)?;
        }
        Ok(None)
    }

    /// Hand out what we have.
    pub fn hand_out(&self, conn: &RustConnection, e: &SelectionRequestEvent) -> Result<()> {
        let atoms = &self.atoms;
        // Very old programs name no property.
        let property = if e.property == x11rb::NONE {
            e.target
        } else {
            e.property
        };
        let is_text = [atoms.UTF8_STRING, atoms.PLAIN].contains(&e.target);
        let text = match &self.ours {
            Some(Clip::Text(text)) if is_text => Some(text.clone()),
            Some(Clip::Files { cut, .. }) if e.target == atoms.KDE_CUT => {
                Some(u8::from(*cut).to_string())
            }
            Some(Clip::Files { paths, .. }) if is_text => {
                let paths: Vec<_> = paths.iter().map(|p| p.display().to_string()).collect();
                Some(paths.join("\n"))
            }
            Some(Clip::Files { paths, .. }) if e.target == atoms.URIS => {
                Some(write_uris(paths, "\r\n") + "\r\n")
            }
            Some(Clip::Files { paths, cut }) if e.target == atoms.GNOME => {
                let word = if *cut { "cut" } else { "copy" };
                Some(format!("{word}\n{}", write_uris(paths, "\n")))
            }
            _ => None,
        };
        let replace = PropMode::REPLACE;
        let mut answer = property;
        if let Some(text) = text.filter(|text| text.len() < conn.maximum_request_bytes() - 64) {
            let data = text.as_bytes();
            conn.change_property8(replace, e.requestor, property, e.target, data)?;
        } else if e.target == atoms.TARGETS && self.ours.is_some() {
            let mut targets = vec![atoms.TARGETS, atoms.UTF8_STRING, atoms.PLAIN];
            if matches!(self.ours, Some(Clip::Files { .. })) {
                targets.extend([atoms.GNOME, atoms.URIS, atoms.KDE_CUT]);
            }
            let kind = AtomEnum::ATOM;
            conn.change_property32(replace, e.requestor, property, kind, &targets)?;
        } else {
            answer = x11rb::NONE;
        }
        let notice = SelectionNotifyEvent {
            response_type: SELECTION_NOTIFY_EVENT,
            sequence: 0,
            time: e.time,
            requestor: e.requestor,
            selection: e.selection,
            target: e.target,
            property: answer,
        };
        // The other program may be gone by now.
        conn.send_event(false, e.requestor, EventMask::NO_EVENT, notice)?
            .ignore_error();
        conn.flush()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_of_other_programs() {
        let paths: Vec<PathBuf> = vec!["/a b/ż.txt".into(), "/c".into()];
        let text = format!("cut\n{}", write_uris(&paths, "\n"));
        assert_eq!(text, "cut\nfile:///a%20b/%C5%BC.txt\nfile:///c");
        assert_eq!(
            read_files(&text),
            Some(Clip::Files {
                paths: paths.clone(),
                cut: true
            })
        );
        for text in ["", "copy", "move\nfile:///a", "copy\nhttp://a/b"] {
            assert_eq!(read_files(text), None, "{text}");
        }
        let cut = false;
        let list = format!("# KDE\r\n{}\r\n", write_uris(&paths, "\r\n"));
        assert_eq!(read_uris(&list), Some(Clip::Files { paths, cut }));
        for text in ["", "https://example.org/a", "file:///a\nhttps://b/c"] {
            assert_eq!(read_uris(text), None, "{text}");
        }
    }
}
