//! Colours and rotation of the screens, through RandR.

use oneros_x11::Result;
use x11rb::connection::RequestConnection as _;
use x11rb::protocol::randr::{self, ConnectionExt as _, Crtc, Rotation};

use super::Shell;

/// Share of red, green and blue that is left with the night light: about 4000 K.
const WARM: [f64; 3] = [1.0, 0.81, 0.62];

/// The brightness for each value of one colour, evenly up to this share.
fn ramp(size: u16, share: f64) -> Vec<u16> {
    let last = f64::from(size.max(2) - 1);
    (0..size)
        .map(|value| (f64::from(value) / last * share * 65535.0).round() as u16)
        .collect()
}

impl Shell {
    fn has_randr(&self) -> Result<bool> {
        Ok(self
            .conn
            .extension_information(randr::X11_EXTENSION_NAME)?
            .is_some())
    }

    /// Outputs whose colours can be changed, and how many steps they have.
    fn colored(&self) -> Result<Vec<(Crtc, u16)>> {
        let mut found = Vec::new();
        if self.has_randr()?
            && let Ok(resources) = self
                .conn
                .randr_get_screen_resources_current(self.root)?
                .reply()
        {
            for crtc in resources.crtcs {
                let size = self.conn.randr_get_crtc_gamma_size(crtc)?.reply();
                let size = size.map_or(0, |reply| reply.size);
                found.extend((size > 1).then_some((crtc, size)));
            }
        }
        Ok(found)
    }

    pub(super) fn can_be_warm(&self) -> Result<bool> {
        Ok(!self.colored()?.is_empty())
    }

    /// Bring the colours in line with the settings, if they changed.
    pub(super) fn apply_night_light(&mut self) -> Result<()> {
        let warm = self.appearance.night_light;
        if self.warm != warm {
            self.warm = warm;
            let shares = if warm { WARM } else { [1.0; 3] };
            for (crtc, size) in self.colored()? {
                let [red, green, blue] = shares.map(|share| ramp(size, share));
                self.conn
                    .randr_set_crtc_gamma(crtc, &red, &green, &blue)?
                    .ignore_error();
            }
        }
        Ok(())
    }

    /// Whether the screen is turned. `None` if it cannot be.
    pub(super) fn turned(&self) -> Result<Option<bool>> {
        if !self.has_randr()? {
            return Ok(None);
        }
        let Ok(info) = self.conn.randr_get_screen_info(self.root)?.reply() else {
            return Ok(None);
        };
        let upright = info.rotation.contains(Rotation::ROTATE0);
        let can = info.rotations.contains(Rotation::ROTATE90);
        Ok(can.then_some(!upright))
    }

    /// Turn the screen to the left, or back.
    pub(super) fn turn(&self, turned: bool) -> Result<()> {
        let info = self.conn.randr_get_screen_info(self.root)?.reply()?;
        let rotation = if turned {
            Rotation::ROTATE90
        } else {
            Rotation::ROTATE0
        };
        let (now, rate) = (x11rb::CURRENT_TIME, info.rate);
        let request = self.conn.randr_set_screen_config(
            self.root,
            now,
            info.config_timestamp,
            info.size_id,
            rotation,
            rate,
        )?;
        if let Err(error) = request.reply() {
            oneros_core::note!("oneros-panel: cannot turn the screen: {error}");
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_rise_evenly() {
        assert_eq!(ramp(3, 1.0), [0, 32768, 65535]);
        assert_eq!(ramp(256, 0.5)[255], 32768);
        assert_eq!(ramp(1, 1.0), [0]);
    }
}
