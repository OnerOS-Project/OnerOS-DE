//! Which monitors there are, how they are arranged, and stored arrangements.

use std::fmt::Write as _;
use std::path::PathBuf;

use crate::geometry::Rect;
use crate::settings;
use crate::timing::{self, Timing, USUAL};

/// Edges closer than this part of a monitor's side meet when it is moved.
const NEAR: i32 = 12;
const MOST_PROFILES: usize = 40;
const LONGEST_NAME: usize = 40;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Turn {
    #[default]
    Normal,
    Left,
    /// Upside down.
    Over,
    Right,
}

impl Turn {
    pub const ALL: [Self; 4] = [Self::Normal, Self::Left, Self::Over, Self::Right];

    fn name(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Left => "left",
            Self::Over => "inverted",
            Self::Right => "right",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mode {
    pub width: u32,
    pub height: u32,
    /// Pictures in a thousand seconds.
    pub rate: u32,
}

impl Mode {
    pub fn size(self) -> (u32, u32) {
        (self.width, self.height)
    }
}

/// How a monitor is used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Use {
    pub mode: Mode,
    pub at: (i32, i32),
    pub turn: Turn,
}

impl Use {
    pub fn area(self) -> Rect {
        let (w, h) = (self.mode.width as i32, self.mode.height as i32);
        let (w, h) = match self.turn {
            Turn::Normal | Turn::Over => (w, h),
            Turn::Left | Turn::Right => (h, w),
        };
        Rect::new(self.at.0, self.at.1, w, h)
    }
}

/// A connected monitor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Display {
    /// Of the connector, such as `HDMI-1`.
    pub name: String,
    /// Stays with the monitor if it is connected elsewhere. Without spaces.
    pub id: String,
    /// For people.
    pub label: String,
    /// The largest first. Never empty.
    pub modes: Vec<Mode>,
    /// What the monitor prefers.
    pub best: Mode,
    pub turns: Vec<Turn>,
    /// The most that all monitors together may take on this server.
    pub limit: (u32, u32),
    /// Connected without a digital cable.
    pub analogue: bool,
    /// `None` while it is off.
    pub on: Option<Use>,
    pub primary: bool,
}

impl Display {
    /// Add a mode, unless there is one with this size and rate.
    pub fn add(&mut self, mode: Mode) {
        if !self.modes.contains(&mode) {
            self.modes.push(mode);
            let order = |mode: &Mode| (mode.width * mode.height, mode.width, mode.rate);
            self.modes
                .sort_by_key(|mode| std::cmp::Reverse(order(mode)));
        }
    }

    /// Whether one of its own sizes is as large.
    fn shows(&self, size: (u32, u32)) -> bool {
        let mut own = self.modes.iter();
        own.any(|own| size.0 <= own.width && size.1 <= own.height)
    }

    /// Offer the usual sizes that the monitor can surely show but does not list.
    pub fn add_usual(&mut self) {
        for size in USUAL {
            let fits = size.0 <= self.limit.0 && size.1 <= self.limit.1;
            if self.shows(size) && fits && !self.sizes().contains(&size) {
                self.add(Timing::new(size, 60, !self.analogue).mode());
            }
        }
    }

    /// Every size once, the largest first.
    pub fn sizes(&self) -> Vec<(u32, u32)> {
        let mut sizes: Vec<_> = self.modes.iter().map(|mode| mode.size()).collect();
        sizes.dedup();
        sizes
    }

    /// The rates of a size, the highest first.
    pub fn rates(&self, size: (u32, u32)) -> Vec<Mode> {
        let mut modes = self.modes.clone();
        modes.retain(|mode| mode.size() == size);
        modes
    }

    /// The mode of this size whose rate is closest.
    fn mode(&self, size: (u32, u32), rate: u32) -> Option<Mode> {
        let rates = self.rates(size).into_iter();
        rates.min_by_key(|mode| mode.rate.abs_diff(rate))
    }
}

fn area(display: &Display) -> Option<Rect> {
    display.on.map(Use::area)
}

/// Whether two monitors share a part of an edge.
fn touch(a: Rect, b: Rect) -> bool {
    let across = a.x < b.right() && b.x < a.right();
    let along = a.y < b.bottom() && b.y < a.bottom();
    (across && (a.bottom() == b.y || b.bottom() == a.y))
        || (along && (a.right() == b.x || b.right() == a.x))
}

/// The place closest to `wanted` where a monitor touches one of the others and
/// covers none. Without gaps, the pointer can reach every monitor.
fn settle(wanted: Rect, others: &[Rect]) -> Rect {
    let (w, h) = (wanted.width, wanted.height);
    let mut places = Vec::new();
    for other in others {
        // Along the edge, but with a common part, and in line if nearly so.
        let slide = |at: i32, size: i32, from: i32, length: i32| {
            let common = size.min(length) / 4;
            let at = at.clamp(from - size + common, from + length - common);
            let near = size.min(length) / NEAR;
            let lines = [from, from + length - size, from + (length - size) / 2];
            let line = lines.into_iter().find(|line| (at - line).abs() <= near);
            [at, line.unwrap_or(at)]
        };
        for y in slide(wanted.y, h, other.y, other.height) {
            places.push((other.right(), y));
            places.push((other.x - w, y));
        }
        for x in slide(wanted.x, w, other.x, other.width) {
            places.push((x, other.bottom()));
            places.push((x, other.y - h));
        }
        // Between two others there may be room only at their corners.
        for x in [other.x, other.right() - w] {
            places.extend([(x, other.bottom()), (x, other.y - h)]);
        }
        for y in [other.y, other.bottom() - h] {
            places.extend([(other.right(), y), (other.x - w, y)]);
        }
    }
    let areas = places.into_iter().map(|(x, y)| Rect::new(x, y, w, h));
    let free = areas.filter(|area| !others.iter().any(|other| other.intersects(*area)));
    let far = |area: &Rect| {
        let (x, y) = (i64::from(area.x - wanted.x), i64::from(area.y - wanted.y));
        let near = i64::from(w.max(h) / NEAR);
        // In line counts as if it were exactly there.
        let line = others.iter().any(|other| {
            touch(*area, *other)
                && (area.y == other.y
                    || area.x == other.x
                    || area.bottom() == other.bottom()
                    || area.right() == other.right())
        });
        let distance = x * x + y * y;
        if line {
            distance - near * near
        } else {
            distance
        }
    };
    free.min_by_key(far).unwrap_or(wanted)
}

/// Whether all monitors show the same.
pub fn is_mirrored(displays: &[Display]) -> bool {
    let mut areas = displays.iter().filter_map(area);
    let Some(first) = areas.next() else {
        return false;
    };
    let mut others = areas.peekable();
    others.peek().is_some() && others.all(|other| (other.x, other.y) == (first.x, first.y))
}

/// Sizes that every monitor in use can show.
pub fn common_sizes(displays: &[Display]) -> Vec<(u32, u32)> {
    let mut all = displays.iter();
    let mut sizes = all.next().map(Display::sizes).unwrap_or_default();
    for display in all {
        let others = display.sizes();
        sizes.retain(|size| others.contains(size));
    }
    sizes
}

/// Close gaps and overlaps, with the upper left corner at zero. `moved` is a
/// monitor that has to give way to the others.
pub fn tidy(displays: &mut [Display], moved: Option<usize>) {
    let on = |at: &usize| displays[*at].on.is_some();
    let mut order: Vec<usize> = (0..displays.len()).filter(on).collect();
    if !order.is_empty() && !order.iter().any(|at| displays[*at].primary) {
        for (at, display) in displays.iter_mut().enumerate() {
            display.primary = at == order[0];
        }
    }
    let center = |at: usize| area(&displays[at]).unwrap_or_default().center();
    let main = order.iter().find(|at| displays[**at].primary);
    let main = main.map_or((0, 0), |at| center(*at));
    order.sort_by_key(|at| {
        let (x, y) = center(*at);
        let far = i64::from((x - main.0).abs()) + i64::from((y - main.1).abs());
        (Some(*at) == moved, !displays[*at].primary, far)
    });
    let mirrored = is_mirrored(displays);
    let mut placed: Vec<Rect> = Vec::new();
    for at in order {
        let Some(used) = &mut displays[at].on else {
            continue;
        };
        if !mirrored && !placed.is_empty() {
            let place = settle(used.area(), &placed);
            used.at = (place.x, place.y);
        }
        placed.push(used.area());
    }
    let left = placed.iter().map(|area| area.x).min().unwrap_or(0);
    let top = placed.iter().map(|area| area.y).min().unwrap_or(0);
    for used in displays
        .iter_mut()
        .filter_map(|display| display.on.as_mut())
    {
        used.at = (used.at.0 - left, used.at.1 - top);
    }
}

/// Whether the server has room for all of this.
pub fn has_room(displays: &[Display]) -> bool {
    let areas = || displays.iter().filter_map(area);
    let right = areas().map(Rect::right).max().unwrap_or(0);
    let bottom = areas().map(Rect::bottom).max().unwrap_or(0);
    let limit = displays.first().map_or((0, 0), |display| display.limit);
    right <= limit.0 as i32 && bottom <= limit.1 as i32
}

/// Turn the picture of a monitor. If that needs more room than there is, it
/// gets the largest size that fits. Returns whether there is one.
pub fn rotate(displays: &mut [Display], at: usize, turn: Turn) -> bool {
    let before = displays.to_vec();
    let Some(used) = displays[at].on else {
        return false;
    };
    let others = displays[at].modes.clone();
    for mode in [used.mode].into_iter().chain(others) {
        displays[at].on = Some(Use { mode, turn, ..used });
        tidy(displays, None);
        if has_room(displays) {
            return true;
        }
        displays.clone_from_slice(&before);
    }
    false
}

/// Turn a monitor on, at the right of the others.
pub fn turn_on(displays: &mut [Display], at: usize) {
    let right = displays.iter().filter_map(area).map(Rect::right).max();
    let best = displays[at].best;
    displays[at].on = Some(Use {
        mode: best,
        at: (right.unwrap_or(0), 0),
        turn: Turn::Normal,
    });
    tidy(displays, Some(at));
}

/// Turn a monitor off, unless it is the last one.
pub fn turn_off(displays: &mut [Display], at: usize) -> bool {
    let others = displays.iter().enumerate();
    if !others.into_iter().any(|(i, d)| i != at && d.on.is_some()) {
        return false;
    }
    (displays[at].on, displays[at].primary) = (None, false);
    tidy(displays, None);
    true
}

pub fn make_primary(displays: &mut [Display], at: usize) {
    for (index, display) in displays.iter_mut().enumerate() {
        display.primary = index == at;
    }
}

/// Show the same everywhere, as large as all can. Returns whether they can.
pub fn mirror(displays: &mut [Display], size: Option<(u32, u32)>) -> bool {
    let sizes = common_sizes(displays);
    let size = size.filter(|size| sizes.contains(size));
    // Some take larger ones than they have pixels, and shrink the picture.
    let sharp = |size: &&(u32, u32)| {
        let mut bests = displays.iter().map(|display| display.best);
        bests.all(|best| size.0 <= best.width && size.1 <= best.height)
    };
    let usual = sizes.iter().find(sharp).or(sizes.first()).copied();
    let Some(size) = size.or(usual) else {
        return false;
    };
    for display in displays.iter_mut() {
        let rate = display.on.map_or(display.best.rate, |used| used.mode.rate);
        display.on = display.mode(size, rate).map(|mode| Use {
            mode,
            at: (0, 0),
            turn: Turn::Normal,
        });
    }
    tidy(displays, None);
    true
}

/// Show something else on each, side by side.
pub fn extend(displays: &mut [Display]) {
    let mut right = 0;
    for display in displays.iter_mut() {
        let used = Use {
            mode: display.best,
            at: (right, 0),
            turn: Turn::Normal,
        };
        right = used.area().right();
        display.on = Some(used);
    }
    tidy(displays, None);
}

/// Which monitors show what, for a choice between few.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Show {
    First,
    Mirror,
    Extend,
    Second,
}

impl Show {
    pub const ALL: [Self; 4] = [Self::First, Self::Mirror, Self::Extend, Self::Second];
}

/// The monitor that belongs to the computer, or else the first one.
fn first(displays: &[Display]) -> usize {
    let own = |display: &Display| {
        let mut names = ["eDP", "LVDS", "DSI"].iter();
        names.any(|name| display.name.starts_with(name))
    };
    displays.iter().position(own).unwrap_or(0)
}

/// Arrange the monitors like this. Returns whether they can.
pub fn show(displays: &mut [Display], how: Show) -> bool {
    let first = first(displays);
    let only = match how {
        Show::Extend | Show::Mirror if displays.len() < 2 => return false,
        Show::Extend => {
            extend(displays);
            make_primary(displays, first);
            return true;
        }
        Show::Mirror => return mirror(displays, None),
        Show::First => (!displays.is_empty()).then_some(first),
        Show::Second => (0..displays.len()).find(|at| *at != first),
    };
    let Some(only) = only else {
        return false;
    };
    if displays[only].on.is_none() {
        turn_on(displays, only);
    }
    for (at, display) in displays.iter_mut().enumerate() {
        if at != only {
            display.on = None;
        }
    }
    make_primary(displays, only);
    tidy(displays, None);
    true
}

/// How they are arranged now, if it is one of these.
pub fn shown(displays: &[Display]) -> Option<Show> {
    let on = |display: &Display| display.on.is_some();
    match displays.iter().filter(|display| on(display)).count() {
        1 if on(&displays[first(displays)]) => Some(Show::First),
        1 => Some(Show::Second),
        count if count < displays.len() => None,
        0 => None,
        _ if is_mirrored(displays) => Some(Show::Mirror),
        _ => Some(Show::Extend),
    }
}

/// Monitors were connected or taken away. `known` are the identifiers from
/// before; new monitors are turned on beside the others.
pub fn adapt(displays: &mut [Display], known: &[String]) {
    for at in 0..displays.len() {
        if displays[at].on.is_none() && !known.contains(&displays[at].id) {
            turn_on(displays, at);
        }
    }
    if !displays.is_empty() && displays.iter().all(|display| display.on.is_none()) {
        turn_on(displays, 0);
    }
    tidy(displays, None);
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Entry {
    id: String,
    on: Option<Use>,
    primary: bool,
}

/// An arrangement for certain monitors.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Profile {
    /// Empty for the one that was used last.
    pub name: String,
    entries: Vec<Entry>,
}

impl Profile {
    fn new(name: &str, displays: &[Display]) -> Self {
        let entry = |display: &Display| Entry {
            id: display.id.clone(),
            on: display.on,
            primary: display.primary,
        };
        Self {
            name: name.to_owned(),
            entries: displays.iter().map(entry).collect(),
        }
    }

    /// Whether exactly its monitors are connected.
    pub fn fits(&self, displays: &[Display]) -> bool {
        let has = |entry: &Entry| displays.iter().any(|display| display.id == entry.id);
        self.entries.len() == displays.len() && self.entries.iter().all(has)
    }

    /// Whether the monitors are arranged like this now.
    pub fn is_used(&self, displays: &[Display]) -> bool {
        let mut wanted = displays.to_vec();
        self.apply(&mut wanted) && wanted == displays
    }

    /// Arrange the monitors like this. Returns whether it was possible.
    pub fn apply(&self, displays: &mut [Display]) -> bool {
        if !self.fits(displays) || self.entries.iter().all(|entry| entry.on.is_none()) {
            return false;
        }
        for entry in &self.entries {
            let Some(display) = displays.iter_mut().find(|display| display.id == entry.id) else {
                return false;
            };
            display.primary = entry.primary && entry.on.is_some();
            // A size that somebody typed is not known to a new server. Only one
            // that the monitor can surely show comes back without a question.
            if let Some(used) = entry.on
                && !display.sizes().contains(&used.mode.size())
                && display.shows(used.mode.size())
                && timing::is_sensible(used.mode.size(), (used.mode.rate + 500) / 1000)
            {
                display.add(Timing::of(used.mode, !display.analogue).mode());
            }
            display.on = entry.on.map(|used| Use {
                // Another cable may not allow it any more.
                mode: display
                    .mode(used.mode.size(), used.mode.rate)
                    .unwrap_or(display.best),
                turn: if display.turns.contains(&used.turn) {
                    used.turn
                } else {
                    Turn::Normal
                },
                ..used
            });
        }
        // Only changes something if a mode was missing, or the file was edited.
        tidy(displays, None);
        true
    }

    /// Few words about it.
    pub fn summary(&self) -> String {
        let on: Vec<String> = self
            .entries
            .iter()
            .filter_map(|entry| entry.on)
            .map(|used| format!("{} × {}", used.mode.width, used.mode.height))
            .collect();
        match self.entries.len() - on.len() {
            0 => on.join(", "),
            off => format!("{}, wyłączone: {off}", on.join(", ")),
        }
    }
}

/// All stored arrangements.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Profiles(Vec<Profile>);

impl Profiles {
    /// Those with a name.
    pub fn named(&self) -> impl Iterator<Item = &Profile> {
        self.0.iter().filter(|profile| !profile.name.is_empty())
    }

    /// What was used last with these monitors.
    pub fn last(&self, displays: &[Display]) -> Option<&Profile> {
        let mut all = self.0.iter();
        all.find(|profile| profile.name.is_empty() && profile.fits(displays))
    }

    /// Remember what is used now.
    pub fn remember(&mut self, displays: &[Display]) {
        self.0
            .retain(|profile| !profile.name.is_empty() || !profile.fits(displays));
        self.0.insert(0, Profile::new("", displays));
        self.0.truncate(MOST_PROFILES);
    }

    /// Store under a name, in place of another one with that name.
    pub fn store(&mut self, name: &str, displays: &[Display]) -> bool {
        let name: String = name
            .trim()
            .chars()
            .filter(|c| !c.is_control() && !"[]".contains(*c))
            .take(LONGEST_NAME)
            .collect();
        if name.is_empty() {
            return false;
        }
        let new = Profile::new(&name, displays);
        if let Some(old) = self.0.iter_mut().find(|profile| profile.name == name) {
            *old = new;
            return true;
        }
        let room = self.0.len() < MOST_PROFILES;
        if room {
            self.0.push(new);
        }
        room
    }

    pub fn remove(&mut self, name: &str) {
        self.0.retain(|profile| profile.name != name);
    }

    /// Lines that make no sense are left out.
    pub fn parse(text: &str) -> Self {
        let mut profiles: Vec<Profile> = Vec::new();
        for line in text.lines().map(str::trim) {
            if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
                profiles.push(Profile {
                    name: name.trim().to_owned(),
                    entries: Vec::new(),
                });
            } else if let Some(profile) = profiles.last_mut()
                && let Some(entry) = parse_entry(line)
            {
                profile.entries.push(entry);
            }
        }
        profiles.retain(|profile| !profile.entries.is_empty());
        profiles.truncate(MOST_PROFILES);
        Self(profiles)
    }

    fn write(&self) -> String {
        let mut text = String::from(
            "# Arrangements of monitors, written by the settings. The one without a\n\
             # name is what was used last with these monitors.\n",
        );
        for profile in &self.0 {
            // Writing to a string cannot fail.
            writeln!(text, "\n[{}]", profile.name).ok();
            for Entry { id, on, primary } in &profile.entries {
                let Some(Use { mode, at, turn }) = on else {
                    writeln!(text, "{id} = off").ok();
                    continue;
                };
                let Mode {
                    width,
                    height,
                    rate,
                } = mode;
                let (x, y) = at;
                write!(text, "{id} = {width}x{height} {rate} {x},{y}").ok();
                write!(text, " {}", turn.name()).ok();
                writeln!(text, "{}", if *primary { " primary" } else { "" }).ok();
            }
        }
        text
    }

    fn file() -> Option<PathBuf> {
        Some(settings::directory()?.join("displays.conf"))
    }

    pub fn load() -> Self {
        let text = Self::file().and_then(|file| std::fs::read_to_string(file).ok());
        text.map(|text| Self::parse(&text)).unwrap_or_default()
    }

    pub fn save(&self) -> std::io::Result<()> {
        let file = Self::file().ok_or(std::io::ErrorKind::NotFound)?;
        settings::replace(&file, &self.write())
    }
}

fn parse_entry(line: &str) -> Option<Entry> {
    const LARGEST: u32 = 32_767;
    let (id, value) = line.split_once(" = ")?;
    let id = id.trim().to_owned();
    if id.is_empty() || id.starts_with('#') {
        return None;
    }
    let mut words = value.split_whitespace();
    let size = words.next()?;
    if size == "off" {
        return Some(Entry {
            id,
            on: None,
            primary: false,
        });
    }
    let (width, height) = size.split_once('x')?;
    let (width, height) = (width.parse().ok()?, height.parse().ok()?);
    let rate = words.next()?.parse().ok()?;
    let (x, y) = words.next()?.split_once(',')?;
    let at: (i32, i32) = (x.parse().ok()?, y.parse().ok()?);
    let turn = words.next()?;
    let turn = Turn::ALL.into_iter().find(|t| t.name() == turn)?;
    let sizes = 1..=LARGEST;
    let places = 0..=LARGEST as i32;
    if !sizes.contains(&width) || !sizes.contains(&height) {
        return None;
    }
    if !places.contains(&at.0) || !places.contains(&at.1) {
        return None;
    }
    let mode = Mode {
        width,
        height,
        rate,
    };
    Some(Entry {
        id,
        on: Some(Use { mode, at, turn }),
        primary: words.next() == Some("primary"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn display(name: &str, sizes: &[(u32, u32)]) -> Display {
        let mode = |(width, height): &(u32, u32)| Mode {
            width: *width,
            height: *height,
            rate: 60_000,
        };
        let modes: Vec<Mode> = sizes.iter().map(mode).collect();
        Display {
            name: name.to_owned(),
            id: format!("{name}-id"),
            label: name.to_owned(),
            best: modes[0],
            modes,
            turns: Turn::ALL.to_vec(),
            limit: (16_384, 16_384),
            analogue: false,
            on: None,
            primary: false,
        }
    }

    #[test]
    fn turning_takes_a_smaller_size_where_there_is_no_room() {
        let mut one = vec![display("A", &[(1600, 1200), (1024, 768)])];
        one[0].limit = (1600, 1200);
        extend(&mut one);
        assert!(rotate(&mut one, 0, Turn::Right));
        let used = one[0].on.unwrap();
        assert_eq!((used.turn, used.mode.size()), (Turn::Right, (1024, 768)));
        assert!(has_room(&one));
        // Nothing fits: all stays as it was.
        let mut one = vec![display("A", &[(1600, 1200)])];
        one[0].limit = (1600, 1200);
        extend(&mut one);
        let before = one.clone();
        assert!(!rotate(&mut one, 0, Turn::Left));
        assert_eq!(one, before);
    }

    #[test]
    fn a_typed_size_comes_back() {
        let mut one = vec![display("A", &[(1920, 1080)])];
        let own = Timing::new((1504, 846), 50, true).mode();
        one[0].add(own);
        extend(&mut one);
        one[0].on.as_mut().unwrap().mode = own;
        let profile = Profile::new("", &one);
        // The server was started again.
        let mut new = vec![display("A", &[(1920, 1080)])];
        assert!(profile.apply(&mut new));
        assert_eq!(new[0].on.unwrap().mode, own);
        // A smaller monitor could stay black.
        let mut new = vec![display("A", &[(1280, 720)])];
        assert!(profile.apply(&mut new));
        assert_eq!(new[0].on.unwrap().mode.size(), (1280, 720));
    }

    #[test]
    fn few_arrangements_can_be_chosen_at_once() {
        let mut two = vec![
            display("HDMI-1", &[(1920, 1080), (1280, 720)]),
            display("eDP-1", &[(1366, 768), (1280, 720)]),
        ];
        for how in Show::ALL {
            assert!(show(&mut two, how));
            assert_eq!(shown(&two), Some(how));
            assert_eq!(two.iter().filter(|d| d.primary).count(), 1);
        }
        assert!(two[0].on.is_some() && two[1].on.is_none());
        let mut one = vec![display("A", &[(800, 600)])];
        extend(&mut one);
        assert_eq!(shown(&one), Some(Show::First));
        assert!(!show(&mut one, Show::Second) && !show(&mut one, Show::Extend));
        assert!(show(&mut one, Show::First) && !show(&mut [], Show::First));
    }

    #[test]
    fn usual_sizes_are_offered_up_to_the_best_one() {
        let mut one = display("A", &[(2560, 1440), (640, 480)]);
        one.add_usual();
        assert!(one.sizes().contains(&(1920, 1080)));
        assert!(!one.sizes().contains(&(3840, 2160)));
        assert_eq!(one.sizes()[0], (2560, 1440));
        one.limit = (1600, 1200);
        one.modes.truncate(1);
        one.add_usual();
        assert!(!one.sizes().contains(&(1920, 1080)));
        assert!(one.sizes().contains(&(1280, 720)));
    }

    fn three() -> Vec<Display> {
        let mut all = vec![
            display("A", &[(1920, 1080), (1280, 720)]),
            display("B", &[(1280, 1024), (1280, 720)]),
            display("C", &[(1024, 768)]),
        ];
        extend(&mut all);
        all
    }

    fn places(displays: &[Display]) -> Vec<(i32, i32)> {
        displays.iter().filter_map(|d| d.on).map(|u| u.at).collect()
    }

    /// Everything can be reached and nothing is covered.
    fn check(displays: &[Display]) {
        let areas: Vec<Rect> = displays.iter().filter_map(area).collect();
        for (at, one) in areas.iter().enumerate() {
            let others = || areas.iter().enumerate().filter(|(i, _)| *i != at);
            assert!(others().all(|(_, two)| !one.intersects(*two)), "{areas:?}");
            assert!(areas.len() == 1 || others().any(|(_, two)| touch(*one, *two)));
        }
        assert_eq!(areas.iter().map(|a| a.x).min(), Some(0));
        assert_eq!(areas.iter().map(|a| a.y).min(), Some(0));
        assert_eq!(displays.iter().filter(|d| d.primary).count(), 1);
    }

    #[test]
    fn monitors_never_overlap_or_drift_apart() {
        let mut all = three();
        assert_eq!(places(&all), [(0, 0), (1920, 0), (3200, 0)]);
        check(&all);
        for (at, to) in [
            (1, (0, 1000)),
            (2, (-5000, 300)),
            (0, (100, 100)),
            (1, (90_000, -90_000)),
            (2, (700, 700)),
        ] {
            all[at].on.as_mut().unwrap().at = to;
            tidy(&mut all, Some(at));
            check(&all);
        }
    }

    #[test]
    fn nearly_in_line_becomes_in_line() {
        let mut all = three();
        all.truncate(2);
        all[1].on.as_mut().unwrap().at = (1950, 20);
        tidy(&mut all, Some(1));
        assert_eq!(places(&all), [(0, 0), (1920, 0)]);
        // At the left, the others move.
        all[1].on.as_mut().unwrap().at = (-1200, 300);
        tidy(&mut all, Some(1));
        assert_eq!(places(&all), [(1280, 0), (0, 300)]);
    }

    #[test]
    fn sides_become_in_line_below_too() {
        let mut all = vec![display("A", &[(1280, 800)]), display("B", &[(1024, 768)])];
        extend(&mut all);
        all[1].on.as_mut().unwrap().at = (188, 1100);
        tidy(&mut all, Some(1));
        assert_eq!(places(&all), [(0, 0), (256, 800)]);
    }

    #[test]
    fn a_larger_mode_pushes_the_others_away() {
        let mut all = three();
        let mode = all[0].modes[1];
        all[0].on.as_mut().unwrap().mode = mode;
        tidy(&mut all, None);
        check(&all);
        assert_eq!(places(&all)[1].0, 1280);
        all[0].on.as_mut().unwrap().turn = Turn::Left;
        tidy(&mut all, None);
        check(&all);
        assert_eq!(places(&all)[1].0, 720);
    }

    #[test]
    fn the_last_monitor_stays_on() {
        let mut all = three();
        assert!(turn_off(&mut all, 0));
        assert!(all[1].primary);
        check(&all);
        assert!(turn_off(&mut all, 1));
        assert!(!turn_off(&mut all, 2));
        turn_on(&mut all, 0);
        check(&all);
        assert!(all[2].primary);
    }

    #[test]
    fn mirrors_what_all_can_show() {
        let mut all = three();
        all.truncate(2);
        assert!(mirror(&mut all, None));
        assert!(is_mirrored(&all));
        assert_eq!(all[0].on.unwrap().mode.size(), (1280, 720));
        assert_eq!(places(&all), [(0, 0), (0, 0)]);
        // The other one could show it, but not sharply.
        let large = all[0].best;
        all[1].modes.insert(0, large);
        assert!(mirror(&mut all, None));
        assert_eq!(all[0].on.unwrap().mode.size(), (1280, 720));
        extend(&mut all);
        assert!(!is_mirrored(&all));
        let mut all = three();
        let before = all.clone();
        assert!(!mirror(&mut all, None), "nothing in common");
        assert_eq!(all, before);
    }

    #[test]
    fn profiles_come_back_with_their_monitors() {
        let mut all = three();
        let mut profiles = Profiles::default();
        assert!(!profiles.store(" [] ", &all));
        assert!(profiles.store("Praca [2]", &all));
        turn_off(&mut all, 2);
        all[1].on.as_mut().unwrap().turn = Turn::Right;
        tidy(&mut all, None);
        profiles.remember(&all);
        assert!(profiles.store("Dom", &all));
        let read = Profiles::parse(&profiles.write());
        assert_eq!(read, profiles);
        let names: Vec<_> = read.named().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["Praca 2", "Dom"]);

        let mut now = three();
        assert!(!read.named().nth(1).unwrap().is_used(&now));
        assert!(read.last(&now).unwrap().apply(&mut now));
        assert_eq!(now, all);
        assert!(read.named().nth(1).unwrap().is_used(&now));
        // The same monitors at other connectors, in another order.
        now.reverse();
        now[0].name = "DP-9".to_owned();
        assert!(read.last(&now).is_some());
        now.pop();
        assert!(read.last(&now).is_none());
    }

    #[test]
    fn edited_files_do_no_harm() {
        let text = "x = off\n[a]\nA-id = 99999x1 60 0,0 normal\nB-id = off\n\
                    C-id = 10x\n# D = off\n[b]\nnonsense\n[c]\nA-id = 5x5 1 9000,7 left";
        let profiles = Profiles::parse(text);
        assert_eq!(profiles.named().count(), 2);
        let mut one = vec![display("A", &[(800, 600)])];
        one[0].turns = vec![Turn::Normal];
        extend(&mut one);
        let before = one.clone();
        // A mode and rotation that do not exist, far away.
        assert!(profiles.named().nth(1).unwrap().apply(&mut one));
        assert_eq!(one, before);
        let mut dark = vec![display("B", &[(800, 600)])];
        extend(&mut dark);
        assert!(!profiles.named().next().unwrap().apply(&mut dark));
    }

    #[test]
    fn new_monitors_are_turned_on() {
        let mut all = three();
        let known: Vec<String> = all[..2].iter().map(|d| d.id.clone()).collect();
        all[2].on = None;
        // This one was turned off on purpose.
        all[1].on = None;
        adapt(&mut all, &known);
        assert_eq!(all[1].on, None);
        assert_eq!(places(&all), [(0, 0), (1920, 0)]);
        // The only one that was on is gone.
        let mut left = vec![display("B", &[(800, 600)])];
        adapt(&mut left, &["B-id".to_owned()]);
        assert!(left[0].on.is_some() && left[0].primary);
    }
}
