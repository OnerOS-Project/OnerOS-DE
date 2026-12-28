//! Keeps the shell on the primary monitor, arranges monitors for the settings,
//! and brings back what was used with the ones that are connected.

use std::time::{Duration, Instant};

use oneros_core::displays::{self as model, Display, Profiles, Show};
use oneros_x11::{Result, displays};

use super::{Content, Shell};
use crate::preferences::{Page, Preferences};
use crate::project::Project;
use crate::screens::Screens;

/// Seconds to answer. If nothing can be seen, waiting is all that is left.
const PATIENCE: u8 = 15;
const SECOND: Duration = Duration::from_secs(1);

/// Whether to keep a new arrangement.
pub(super) struct Question {
    before: Vec<Display>,
    left: u8,
}

fn report(error: impl std::fmt::Display) {
    oneros_core::note!("oneros-panel: monitors: {error}");
}

impl Shell {
    /// The monitors have changed. Returns whether to draw everything.
    pub(super) fn read_monitors(&mut self) -> Result<bool> {
        self.follow_connections()?;
        let monitors = displays::monitors(&self.conn, self.root)?;
        let changed = monitors != self.monitors;
        self.stage = monitors[0];
        self.monitors = monitors;
        if changed && self.warm {
            // One that was just turned on has the usual colours.
            self.warm = false;
            self.apply_night_light()?;
        }
        let now = displays::read(&self.conn, self.root)?;
        if let Some((_, view)) = &mut self.preferences {
            view.screens.update(now);
        }
        self.show_settings()?;
        Ok(changed)
    }

    /// Monitors were connected or taken away.
    fn follow_connections(&mut self) -> Result<()> {
        let now = displays::read(&self.conn, self.root)?;
        let ids: Vec<String> = now.iter().map(|display| display.id.clone()).collect();
        if ids == self.connected {
            return Ok(());
        }
        let known = std::mem::replace(&mut self.connected, ids);
        if self.session.is_none() || now.is_empty() {
            // Not our desktop.
            return Ok(());
        }
        // What was asked was about other monitors.
        self.question = None;
        self.deadlines.question = None;
        let mut wanted = now.clone();
        let stored = Profiles::load();
        if !stored
            .last(&now)
            .is_some_and(|last| last.apply(&mut wanted))
        {
            model::adapt(&mut wanted, &known);
        }
        self.use_screens(&now, &wanted)
    }

    fn use_screens(&self, now: &[Display], wanted: &[Display]) -> Result<()> {
        if now != wanted
            && let Err(error) = displays::apply(&self.conn, self.root, wanted)
        {
            report(error);
        }
        Ok(())
    }

    /// At the start: arrange the monitors as the last time.
    pub(super) fn restore_screens(&mut self) -> Result<()> {
        displays::probe(&self.conn, self.root)?;
        let mut now = displays::read(&self.conn, self.root)?;
        self.connected = now.iter().map(|display| display.id.clone()).collect();
        if self.session.is_some() {
            let before = now.clone();
            let stored = Profiles::load();
            if stored
                .last(&before)
                .is_some_and(|last| last.apply(&mut now))
            {
                self.use_screens(&before, &now)?;
            }
        }
        // The answers to all this wait as events.
        Ok(())
    }

    pub(super) fn connect_screens(&self, page: Page, view: &mut Preferences) -> Result<()> {
        if page == Page::Displays {
            displays::probe(&self.conn, self.root)?;
        }
        let now = displays::read(&self.conn, self.root)?;
        view.screens = Screens::new(now, Profiles::load());
        view.screens.left = self.question.as_ref().map(|question| question.left);
        Ok(())
    }

    /// The choice of Win+P, in the middle of the screen.
    pub(super) fn open_project(&mut self) -> Result<()> {
        self.close_menu()?;
        // A monitor may have come that nobody told about.
        displays::probe(&self.conn, self.root)?;
        let now = displays::read(&self.conn, self.root)?;
        let Some(bar) = Project::new(self.scale, &now) else {
            return Ok(());
        };
        let area = self.middle(bar.picture());
        self.open_popup(Content::Project(bar), area)
    }

    /// Let the monitors show this, and remember it. There is no question: the
    /// same keys lead back, also where nothing can be seen.
    pub(super) fn project(&mut self, how: Show) -> Result<()> {
        self.close_menu()?;
        let mut wanted = displays::read(&self.conn, self.root)?;
        if !model::show(&mut wanted, how) {
            let detail = "Ekrany nie mają wspólnej rozdzielczości".to_owned();
            return self.notify("Nie udało się".to_owned(), detail, None);
        }
        if let Err(error) = displays::apply(&self.conn, self.root, &wanted) {
            report(&error);
            return self.notify("Nie udało się".to_owned(), error.to_string(), None);
        }
        self.question = None;
        self.keep_screens()
    }

    /// Use what was planned in the settings, and ask whether it is right.
    pub(super) fn arrange_screens(&mut self) -> Result<()> {
        let before = displays::read(&self.conn, self.root)?;
        let Some((_, view)) = &mut self.preferences else {
            return Ok(());
        };
        let wanted = view.screens.plan.clone();
        if let Err(error) = displays::apply(&self.conn, self.root, &wanted) {
            report(&error);
            view.screens.discard();
            view.screens.problem = Some(format!("Nie udało się: {error}"));
            return self.show_settings();
        }
        self.question = Some(Question {
            before,
            left: PATIENCE + 1,
        });
        self.count_down()
    }

    /// Another second has passed.
    pub(super) fn count_down(&mut self) -> Result<()> {
        let Some(question) = &mut self.question else {
            return Ok(());
        };
        question.left -= 1;
        let left = question.left;
        if left == 0 {
            return self.bring_back_screens();
        }
        self.deadlines.question = Some(Instant::now() + SECOND);
        self.show_answer(Some(left))
    }

    fn show_answer(&mut self, left: Option<u8>) -> Result<()> {
        let now = displays::read(&self.conn, self.root)?;
        if let Some((_, view)) = &mut self.preferences {
            view.screens.update(now);
            view.screens.left = left;
        }
        self.show_settings()
    }

    /// The new arrangement is right.
    pub(super) fn keep_screens(&mut self) -> Result<()> {
        self.question = None;
        self.deadlines.question = None;
        let now = displays::read(&self.conn, self.root)?;
        let mut stored = Profiles::load();
        stored.remember(&now);
        let saved = stored.save();
        if let Some((_, view)) = &mut self.preferences {
            view.screens.profiles = stored;
            if let Err(error) = saved {
                report(&error);
                view.screens.problem = Some(format!("Nie udało się zapisać: {error}"));
            }
        }
        self.show_answer(None)
    }

    pub(super) fn bring_back_screens(&mut self) -> Result<()> {
        self.deadlines.question = None;
        if let Some(question) = self.question.take()
            && let Err(error) = displays::apply(&self.conn, self.root, &question.before)
        {
            report(error);
        }
        self.show_answer(None)
    }

    pub(super) fn store_profiles(&mut self) {
        if let Some((_, view)) = &mut self.preferences
            && let Err(error) = view.screens.profiles.save()
        {
            report(&error);
            view.screens.problem = Some(format!("Nie udało się zapisać: {error}"));
        }
    }
}
