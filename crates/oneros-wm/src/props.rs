//! Reading and writing window properties. All values from applications are
//! untrusted; anything malformed counts as absent.

use oneros_core::geometry::{Edge, SizeLimits, Strut};
use x11rb::properties::{WmClass, WmHints, WmHintsState, WmSizeHints, WmSizeHintsSpecification};
use x11rb::protocol::xproto::*;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

use crate::Result;
use crate::frame::Decoration;

x11rb::atom_manager! {
    pub Atoms: AtomsCookie {
        UTF8_STRING,
        WM_CHANGE_STATE,
        WM_DELETE_WINDOW,
        WM_PROTOCOLS,
        WM_STATE,
        WM_TAKE_FOCUS,
        _GTK_FRAME_EXTENTS,
        _GTK_THEME_VARIANT,
        _MOTIF_WM_HINTS,
        _NET_ACTIVE_WINDOW,
        _NET_CLIENT_LIST,
        _NET_CLIENT_LIST_STACKING,
        _NET_CLOSE_WINDOW,
        _NET_CURRENT_DESKTOP,
        _NET_DESKTOP_GEOMETRY,
        _NET_DESKTOP_VIEWPORT,
        _NET_FRAME_EXTENTS,
        _NET_NUMBER_OF_DESKTOPS,
        _NET_REQUEST_FRAME_EXTENTS,
        _NET_SUPPORTED,
        _NET_SUPPORTING_WM_CHECK,
        _NET_WM_DESKTOP,
        _NET_WM_MOVERESIZE,
        _NET_WM_NAME,
        _NET_WM_STATE,
        _NET_WM_STATE_FULLSCREEN,
        _NET_WM_STATE_HIDDEN,
        _NET_WM_STATE_MAXIMIZED_HORZ,
        _NET_WM_STATE_MAXIMIZED_VERT,
        _NET_WM_STRUT,
        _NET_WM_STRUT_PARTIAL,
        _NET_WM_WINDOW_TYPE,
        _NET_WM_WINDOW_TYPE_COMBO,
        _NET_WM_WINDOW_TYPE_DESKTOP,
        _NET_WM_WINDOW_TYPE_DIALOG,
        _NET_WM_WINDOW_TYPE_DOCK,
        _NET_WM_WINDOW_TYPE_DROPDOWN_MENU,
        _NET_WM_WINDOW_TYPE_MENU,
        _NET_WM_WINDOW_TYPE_NORMAL,
        _NET_WM_WINDOW_TYPE_POPUP_MENU,
        _NET_WM_WINDOW_TYPE_SPLASH,
        _NET_WM_WINDOW_TYPE_TOOLTIP,
        _NET_WORKAREA,
        _ONEROS_ADJUST,
        _ONEROS_APPEARANCE_CHANGED,
        _XROOTPMAP_ID,
        _ONEROS_BAR_AREA,
        _ONEROS_BAR_TOUCHED,
        _ONEROS_COVERED,
        _ONEROS_FLOATING,
        _ONEROS_LAUNCH,
        _ONEROS_OVERVIEW,
        _ONEROS_FINDER,
        _ONEROS_PROJECT,
        _ONEROS_RESCUED,
        _ONEROS_SNAP,
        _ONEROS_SNAP_OFFER,
        _ONEROS_SWITCHER,
    }
}

impl Atoms {
    /// What `_NET_SUPPORTED` announces. Only list what is implemented.
    pub fn supported(&self) -> Vec<Atom> {
        vec![
            self._ONEROS_LAUNCH,
            self._NET_ACTIVE_WINDOW,
            self._NET_CLIENT_LIST,
            self._NET_CLIENT_LIST_STACKING,
            self._NET_CLOSE_WINDOW,
            self._NET_CURRENT_DESKTOP,
            self._NET_DESKTOP_GEOMETRY,
            self._NET_DESKTOP_VIEWPORT,
            self._NET_FRAME_EXTENTS,
            self._NET_NUMBER_OF_DESKTOPS,
            self._NET_REQUEST_FRAME_EXTENTS,
            self._NET_SUPPORTED,
            self._NET_SUPPORTING_WM_CHECK,
            self._NET_WM_DESKTOP,
            self._NET_WM_MOVERESIZE,
            self._NET_WM_NAME,
            self._NET_WM_STATE,
            self._NET_WM_STATE_FULLSCREEN,
            self._NET_WM_STATE_HIDDEN,
            self._NET_WM_STATE_MAXIMIZED_HORZ,
            self._NET_WM_STATE_MAXIMIZED_VERT,
            self._NET_WM_STRUT,
            self._NET_WM_STRUT_PARTIAL,
            self._NET_WM_WINDOW_TYPE,
            self._NET_WM_WINDOW_TYPE_DESKTOP,
            self._NET_WM_WINDOW_TYPE_DOCK,
            self._NET_WM_WINDOW_TYPE_SPLASH,
            self._NET_WORKAREA,
        ]
    }
}

/// Size and position wishes from `WM_NORMAL_HINTS`.
#[derive(Default)]
pub struct Normal {
    pub limits: SizeLimits,
    pub positioned: bool,
    /// The requested position is that of the content, not of the frame.
    pub static_gravity: bool,
}

pub struct Props<'a> {
    pub conn: &'a RustConnection,
    pub atoms: &'a Atoms,
}

impl Props<'_> {
    pub fn read32(&self, window: Window, property: Atom, limit: u32) -> Result<Vec<u32>> {
        let reply = self
            .conn
            .get_property(false, window, property, AtomEnum::ANY, 0, limit)?
            .reply();
        Ok(reply
            .ok()
            .and_then(|r| r.value32().map(Iterator::collect))
            .unwrap_or_default())
    }

    pub fn write32(
        &self,
        window: Window,
        property: Atom,
        kind: impl Into<Atom>,
        values: &[u32],
    ) -> Result<()> {
        self.conn
            .change_property32(PropMode::REPLACE, window, property, kind, values)?;
        Ok(())
    }

    pub fn title(&self, window: Window) -> Result<String> {
        for (property, utf8) in [
            (self.atoms._NET_WM_NAME, true),
            (AtomEnum::WM_NAME.into(), false),
        ] {
            let reply = self
                .conn
                .get_property(false, window, property, AtomEnum::ANY, 0, 256)?
                .reply();
            let Ok(reply) = reply else { continue };
            if reply.value.is_empty() {
                continue;
            }
            return Ok(if utf8 || reply.type_ == self.atoms.UTF8_STRING {
                String::from_utf8_lossy(&reply.value).into_owned()
            } else {
                // The STRING type is Latin-1, which maps directly to Unicode.
                reply.value.iter().map(|&b| char::from(b)).collect()
            });
        }
        Ok(String::new())
    }

    /// The name of the application, the same for all of its windows.
    pub fn application(&self, window: Window) -> Result<String> {
        let class = WmClass::get(self.conn, window)?.reply();
        let Some(class) = class.ok().flatten() else {
            return Ok(String::new());
        };
        let name = Some(class.class()).filter(|name| !name.is_empty());
        let name = String::from_utf8_lossy(name.unwrap_or(class.instance()));
        Ok(name.to_lowercase())
    }

    pub fn normal(&self, window: Window) -> Result<Normal> {
        let reply = WmSizeHints::get_normal_hints(self.conn, window)?.reply();
        let Some(hints) = reply.ok().flatten() else {
            return Ok(Normal::default());
        };
        let default = SizeLimits::default();
        let min = hints.min_size.or(hints.base_size).unwrap_or(default.min);
        Ok(Normal {
            limits: SizeLimits {
                min,
                max: hints.max_size.unwrap_or(default.max),
                base: hints.base_size.unwrap_or(min),
                step: hints.size_increment.unwrap_or(default.step),
            },
            // Many programs claim to want (0, 0) without meaning it.
            positioned: hints.position.is_some_and(|(source, x, y)| {
                matches!(source, WmSizeHintsSpecification::UserSpecified) || (x, y) != (0, 0)
            }),
            static_gravity: hints.win_gravity == Some(Gravity::STATIC),
        })
    }

    /// Whether we may give the window the focus. Others take it themselves.
    pub fn accepts_focus(&self, window: Window) -> Result<bool> {
        let hints = WmHints::get(self.conn, window)?.reply().ok().flatten();
        Ok(hints.and_then(|h| h.input).unwrap_or(true))
    }

    pub fn starts_minimized(&self, window: Window) -> Result<bool> {
        let hints = WmHints::get(self.conn, window)?.reply().ok().flatten();
        Ok(hints.is_some_and(|h| matches!(h.initial_state, Some(WmHintsState::Iconic))))
    }

    pub fn transient_for(&self, window: Window) -> Result<Option<Window>> {
        let value = self.read32(window, AtomEnum::WM_TRANSIENT_FOR.into(), 1)?;
        Ok(value.first().copied())
    }

    /// What the application leaves to us.
    pub fn decoration(&self, window: Window) -> Result<Decoration> {
        const DECORATIONS: u32 = 1 << 1;
        let hints = self.read32(window, self.atoms._MOTIF_WM_HINTS, 5)?;
        if !matches!(hints[..], [flags, _, 0, ..] if flags & DECORATIONS != 0) {
            return Ok(Decoration::Full);
        }
        // Splash screens, games and the like want nothing at all. Windows of GTK
        // have a title bar of their own, and no edges without a compositing
        // manager. With one they draw a shadow, for which they reserve space.
        let gtk = self.exists(window, self.atoms._GTK_THEME_VARIANT)?;
        let shadow = self.read32(window, self.atoms._GTK_FRAME_EXTENTS, 4)?;
        let kinds = self.read32(window, self.atoms._NET_WM_WINDOW_TYPE, 8)?;
        let ordinary = [
            self.atoms._NET_WM_WINDOW_TYPE_NORMAL,
            self.atoms._NET_WM_WINDOW_TYPE_DIALOG,
        ];
        let ordinary = kinds.first().is_some_and(|kind| ordinary.contains(kind));
        Ok(if gtk && ordinary && shadow.iter().all(|size| *size == 0) {
            Decoration::Line
        } else {
            Decoration::None
        })
    }

    fn exists(&self, window: Window, property: Atom) -> Result<bool> {
        let request = self
            .conn
            .get_property(false, window, property, AtomEnum::ANY, 0, 0)?;
        Ok(request
            .reply()
            .is_ok_and(|reply| reply.type_ != x11rb::NONE))
    }

    pub fn struts(&self, window: Window) -> Result<Vec<Strut>> {
        const EDGES: [Edge; 4] = [Edge::Left, Edge::Right, Edge::Top, Edge::Bottom];
        let mut values = self.read32(window, self.atoms._NET_WM_STRUT_PARTIAL, 12)?;
        if values.len() < 12 {
            values = self.read32(window, self.atoms._NET_WM_STRUT, 4)?;
            values.truncate(4);
        }
        // X11 coordinates fit in 15 bits; larger values are nonsense.
        let clamp = |v: u32| v.min(i16::MAX as u32) as i32;
        Ok(EDGES
            .into_iter()
            .zip(&values)
            .enumerate()
            .map(|(i, (edge, &size))| Strut {
                edge,
                size: clamp(size),
                start: values.get(4 + 2 * i).map_or(0, |&v| clamp(v)),
                end: values
                    .get(5 + 2 * i)
                    .map_or(i32::from(i16::MAX), |&v| clamp(v)),
            })
            .collect())
    }
}
