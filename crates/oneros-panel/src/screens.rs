//! The page of the settings with the monitors: a map to arrange them, their
//! modes, and stored profiles. Changes are planned here and applied together.

use std::cell::Cell;

use oneros_core::color::Rgb;
use oneros_core::displays::{self, Display, Mode, Profiles, Show, Turn};
use oneros_core::geometry::Rect;
use oneros_core::timing::{self, Timing};
use oneros_draw::{Fonts, Icon, NORMAL, Painter, STRONG, TextStyle};
use oneros_ui::Key;
use oneros_ui::controls::{SMALL, Touch, WARNING, button};
use oneros_ui::look::{Look, Place, TEXT};
use oneros_ui::parts::{Question, field};
use oneros_ui::{Held, Text};

use crate::menu::Action;
use crate::project;

const MAP: f32 = 226.0;
const LINE: f32 = 46.0;
/// Room for the name of a row with several choices.
const NAME: f32 = 148.0;
const CHIP: (f32, f32) = (108.0, 30.0);
/// Chips in a narrow window.
const NARROW: f32 = 90.0;
const GAP: f32 = 8.0;
const BUTTON: (f32, f32) = (100.0, 30.0);
/// Sizes that are shown before all are asked for.
const FEW: usize = 7;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Row {
    Map,
    /// Which monitor the rows below are about.
    Which,
    Problem(String),
    On,
    Main,
    Show,
    /// There is only one monitor.
    Alone,
    Sizes,
    Rates,
    Turns,
    Profile(usize),
    Store,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    Monitor(usize),
    Which(usize),
    Discard,
    Apply,
    Restore,
    Keep,
    On,
    Main,
    Show(Show),
    Size(u32, u32),
    MoreSizes,
    /// Type a size.
    Custom,
    Rate(u32),
    Turn(usize),
    Use(usize),
    Remove(usize),
    Name,
    Cancel,
    Store,
}

/// Where the map is while a monitor is moved.
#[derive(Clone, Copy, Debug)]
struct Map {
    scale: f32,
    left: f32,
    top: f32,
}

impl Map {
    fn new(displays: &[Display], place: Place) -> Self {
        let areas = || displays.iter().filter_map(|d| d.on).map(|used| used.area());
        let right = areas().map(Rect::right).max().unwrap_or(1).max(1) as f32;
        let bottom = areas().map(Rect::bottom).max().unwrap_or(1).max(1) as f32;
        // Room at all sides, to put another one there.
        let scale = ((place.w - 120.0) / right).min((place.h - 70.0) / bottom);
        let scale = scale.clamp(0.001, 0.11);
        Self {
            scale,
            left: place.x + (place.w - right * scale) / 2.0,
            top: place.y + (place.h - bottom * scale) / 2.0,
        }
    }

    fn place(&self, area: Rect) -> Place {
        Place::new(
            (self.left + area.x as f32 * self.scale).round(),
            (self.top + area.y as f32 * self.scale).round(),
            (area.width as f32 * self.scale).round(),
            (area.height as f32 * self.scale).round(),
        )
    }
}

struct Drag {
    at: usize,
    map: Map,
    /// Where it is held, in pixels of the monitor.
    grip: (f32, f32),
    moved: bool,
}

#[derive(Default)]
pub struct Screens {
    /// As they are.
    now: Vec<Display>,
    /// As they are shown here.
    pub plan: Vec<Display>,
    pub profiles: Profiles,
    pub problem: Option<String>,
    /// Seconds until the former arrangement comes back by itself.
    pub left: Option<u8>,
    chosen: usize,
    all_sizes: bool,
    drag: Option<Drag>,
    pub naming: Option<Text>,
    /// Where that is typed, as it was drawn.
    pub naming_place: Cell<Option<Place>>,
    /// Lies over the whole window.
    pub asking: Option<Question<()>>,
}

/// Buttons side by side, up to the right edge.
fn buttons(hits: &[Hit], right: f32, middle: f32) -> Vec<(Hit, Place)> {
    let count = hits.len();
    let at = |(at, hit): (usize, &Hit)| {
        let x = right - (count - at) as f32 * (BUTTON.0 + GAP) + GAP;
        let place = Place::new(x, middle - BUTTON.1 / 2.0, BUTTON.0, BUTTON.1);
        (*hit, place)
    };
    hits.iter().enumerate().map(at).collect()
}

/// Columns and lines for some chips, and how wide each can be.
fn chips(count: usize, room: f32) -> (usize, usize, f32) {
    let columns = (((room + GAP) / (NARROW + GAP)) as usize).max(1);
    let all = columns
        .min(((room + GAP) / (CHIP.0 + GAP)).ceil() as usize)
        .max(1);
    let wide = (room + GAP) / all as f32 - GAP;
    (all, count.div_ceil(all).max(1), wide.clamp(40.0, CHIP.0))
}

/// A text in the middle of a place, smaller or shortened if it has to be.
fn word(
    painter: &mut Painter,
    fonts: &mut Fonts,
    text: &str,
    (center, middle): (f32, f32),
    room: f32,
    style: TextStyle,
    color: Rgb,
) {
    let scale = painter.scale();
    for style in [style, SMALL] {
        if fonts.width(text, style, scale) <= room {
            painter.centered(fonts, text, center, middle, style, color);
            return;
        }
    }
    let left = center - room / 2.0;
    painter.text_within(fonts, text, left, middle, SMALL, color, room.max(1.0));
}

fn rate(mode: Mode) -> String {
    let tenths = (mode.rate + 50) / 100;
    if tenths.is_multiple_of(10) {
        format!("{} Hz", tenths / 10)
    } else {
        format!("{},{} Hz", tenths / 10, tenths % 10)
    }
}

fn turn_name(turn: Turn) -> &'static str {
    match turn {
        Turn::Normal => "Normalnie",
        Turn::Left => "W lewo",
        Turn::Over => "Odwrotnie",
        Turn::Right => "W prawo",
    }
}

impl Screens {
    pub fn new(now: Vec<Display>, profiles: Profiles) -> Self {
        let mut screens = Self {
            profiles,
            ..Self::default()
        };
        screens.update(now);
        screens
    }

    /// The monitors have changed, or are the same again.
    pub fn update(&mut self, now: Vec<Display>) {
        if now == self.now {
            return;
        }
        let chosen = self.plan.get(self.chosen).map(|display| display.id.clone());
        let main = now.iter().position(|display| display.primary);
        let same = now
            .iter()
            .position(|display| Some(&display.id) == chosen.as_ref());
        self.chosen = same.or(main).unwrap_or(0);
        self.plan.clone_from(&now);
        self.now = now;
        self.drag = None;
    }

    /// Forget what was planned.
    pub fn discard(&mut self) {
        self.plan.clone_from(&self.now);
        self.drag = None;
    }

    pub fn is_changed(&self) -> bool {
        self.plan != self.now
    }

    pub fn is_dragging(&self) -> bool {
        self.drag.is_some()
    }

    fn current(&self) -> Option<&Display> {
        self.plan.get(self.chosen)
    }

    /// Groups of rows, with their titles.
    pub fn groups(&self) -> Vec<(Option<String>, Vec<Row>)> {
        let Some(current) = self.current() else {
            return Vec::new();
        };
        let several = self.plan.len() > 1;
        let mut first = vec![Row::Map];
        if several {
            first.push(Row::Which);
        }
        first.extend(self.problem.clone().map(Row::Problem));
        let mut groups = vec![(None, first)];
        let show = if several { Row::Show } else { Row::Alone };
        groups.push((Some("Kilka ekranów".to_owned()), vec![show]));
        let mut rows = Vec::new();
        if several {
            rows.push(Row::On);
        }
        if let Some(used) = current.on {
            if several {
                rows.push(Row::Main);
            }
            rows.push(Row::Sizes);
            if current.rates(used.mode.size()).len() > 1 {
                rows.push(Row::Rates);
            }
            if current.turns.len() > 1 && !displays::is_mirrored(&self.plan) {
                rows.push(Row::Turns);
            }
        }
        groups.push((Some(current.label.clone()), rows));
        let mut rows: Vec<Row> = (0..self.profiles.named().count())
            .map(Row::Profile)
            .collect();
        rows.push(Row::Store);
        groups.push((Some("Profile".to_owned()), rows));
        groups
    }

    fn sizes(&self) -> Vec<(u32, u32)> {
        let Some(current) = self.current() else {
            return Vec::new();
        };
        if displays::is_mirrored(&self.plan) {
            displays::common_sizes(&self.plan)
        } else {
            current.sizes()
        }
    }

    /// The sizes that are offered, and whether there are more.
    fn offered(&self) -> (Vec<(u32, u32)>, bool) {
        let mut sizes = self.sizes();
        let more = sizes.len() > FEW + 1;
        if more && !self.all_sizes {
            let current = self.current();
            let used = current.and_then(|d| d.on).map(|used| used.mode.size());
            let best = current.map(|display| display.best.size());
            // The one in use and the best one, then those that people know.
            let rank = |size: &(u32, u32)| {
                let size = Some(*size);
                let known = timing::USUAL.iter().any(|one| Some(*one) == size);
                (size != used, size != best, !known)
            };
            let all = sizes.clone();
            sizes.sort_by_key(rank);
            sizes.truncate(FEW);
            sizes.sort_by_key(|size| all.iter().position(|one| one == size));
        }
        (sizes, more)
    }

    fn rates(&self) -> Vec<Mode> {
        let current = self.current();
        let used = current.and_then(|display| display.on);
        match (current, used) {
            (Some(display), Some(used)) => display.rates(used.mode.size()),
            _ => Vec::new(),
        }
    }

    /// Everything that can be chosen in a row with chips.
    fn choices(&self, row: &Row) -> Vec<Hit> {
        match row {
            Row::Which => (0..self.plan.len()).map(Hit::Which).collect(),
            Row::Sizes => {
                let (sizes, more) = self.offered();
                let sizes = sizes.into_iter().map(|(w, h)| Hit::Size(w, h));
                let own = !displays::is_mirrored(&self.plan);
                let sizes = sizes.chain(more.then_some(Hit::MoreSizes));
                sizes.chain(own.then_some(Hit::Custom)).collect()
            }
            Row::Rates => {
                let rates = self.rates().into_iter();
                rates.map(|mode| Hit::Rate(mode.rate)).collect()
            }
            Row::Turns => {
                let turns = self.current().map_or(0, |display| display.turns.len());
                (0..turns).map(Hit::Turn).collect()
            }
            Row::Show => Show::ALL.map(Hit::Show).to_vec(),
            _ => Vec::new(),
        }
    }

    pub fn height(&self, row: &Row, width: f32) -> f32 {
        let choices = self.choices(row).len();
        match row {
            Row::Map => MAP,
            _ if choices > 0 => {
                let (_, lines, _) = chips(choices, width - NAME - 14.0);
                lines as f32 * (CHIP.1 + GAP) + GAP
            }
            _ => LINE,
        }
    }

    /// What can be used in a row, and where it is.
    pub fn controls(&self, row: &Row, place: Place) -> Vec<(Hit, Place)> {
        let Place { x, y, w, h } = place;
        let (right, middle) = (x + w - 14.0, y + h / 2.0);
        let buttons = |hits: &[Hit]| buttons(hits, right, middle);
        let switch = Place::new(right - 44.0, middle - 12.0, 44.0, 24.0);
        match row {
            Row::Map => {
                let map = self.map(place);
                let all = self.plan.iter().enumerate();
                let all = all.filter_map(|(at, display)| Some((at, display.on?)));
                // The chosen one lies above, and is found first.
                let mut all: Vec<_> = all
                    .map(|(at, used)| (Hit::Monitor(at), map.place(used.area())))
                    .collect();
                all.sort_by_key(|(hit, _)| *hit != Hit::Monitor(self.chosen));
                all
            }
            Row::On => vec![(Hit::On, switch)],
            Row::Main => vec![(Hit::Main, switch)],
            Row::Profile(at) => {
                let bin = Place::new(right - 32.0, middle - 16.0, 32.0, 32.0);
                let mut hits = Vec::new();
                let profile = self.profiles.named().nth(*at);
                if profile.is_some_and(|p| p.fits(&self.now)) {
                    let x = bin.x - GAP - BUTTON.0;
                    let place = Place::new(x, middle - BUTTON.1 / 2.0, BUTTON.0, BUTTON.1);
                    hits.push((Hit::Use(*at), place));
                }
                hits.push((Hit::Remove(*at), bin));
                hits
            }
            Row::Store if self.naming.is_some() => buttons(&[Hit::Cancel, Hit::Store]),
            Row::Store => buttons(&[Hit::Name]),
            Row::Problem(_) => Vec::new(),
            row => {
                let choices = self.choices(row);
                let (columns, _, wide) = chips(choices.len(), w - NAME - 14.0);
                let at = |(at, hit): (usize, Hit)| {
                    let (column, line) = ((at % columns) as f32, (at / columns) as f32);
                    let x = x + NAME + column * (wide + GAP);
                    let y = y + GAP + line * (CHIP.1 + GAP);
                    (hit, Place::new(x, y, wide, CHIP.1))
                };
                choices.into_iter().enumerate().map(at).collect()
            }
        }
    }

    /// The buttons beside the title: for planned changes, or for the question
    /// after them. They never scroll away.
    pub fn bar(&self, place: Place) -> Vec<(Hit, Place)> {
        let (right, middle) = (place.x + place.w, place.y + place.h / 2.0);
        if self.left.is_some() {
            buttons(&[Hit::Restore, Hit::Keep], right, middle)
        } else if self.is_changed() && !self.is_dragging() {
            buttons(&[Hit::Discard, Hit::Apply], right, middle)
        } else {
            Vec::new()
        }
    }

    pub fn draw_bar(&self, painter: &mut Painter, fonts: &mut Fonts, place: Place) {
        if self.left.is_none() {
            return;
        }
        let end = place.x + place.w - 2.0 * (BUTTON.0 + GAP) - 6.0;
        let text = "Zachować ten układ?";
        let wide = fonts.width(text, NORMAL, painter.scale());
        if wide <= end - place.x {
            painter.text(
                fonts,
                text,
                end - wide,
                place.y + place.h / 2.0,
                NORMAL,
                TEXT,
            );
        }
    }

    /// First the question has to be answered.
    pub fn is_usable(&self, hit: Hit) -> bool {
        self.left.is_none() || matches!(hit, Hit::Restore | Hit::Keep)
    }

    fn map(&self, place: Place) -> Map {
        match &self.drag {
            Some(drag) => drag.map,
            None => Map::new(&self.plan, place),
        }
    }

    // Input

    /// Take hold of a monitor. `place` is the whole map.
    pub fn grab(&mut self, at: usize, (x, y): (f32, f32), place: Place) {
        self.chosen = at;
        let map = self.map(place);
        let Some(used) = self.plan.get(at).and_then(|display| display.on) else {
            return;
        };
        let several = self.plan.iter().filter(|d| d.on.is_some()).count() > 1;
        if several && !displays::is_mirrored(&self.plan) {
            let own = map.place(used.area());
            self.drag = Some(Drag {
                at,
                map,
                grip: ((x - own.x) / map.scale, (y - own.y) / map.scale),
                moved: false,
            });
        }
    }

    pub fn drag(&mut self, (x, y): (f32, f32)) -> bool {
        let Some(drag) = &mut self.drag else {
            return false;
        };
        let Some(used) = &mut self.plan[drag.at].on else {
            return false;
        };
        let real = |at: f32, from: f32, grip: f32| {
            ((at - from) / drag.map.scale - grip)
                .round()
                .clamp(-60_000.0, 60_000.0) as i32
        };
        let to = (
            real(x, drag.map.left, drag.grip.0),
            real(y, drag.map.top, drag.grip.1),
        );
        // A click alone moves nothing.
        let far = |a: i32, b: i32| (a - b).abs() as f32 * drag.map.scale > 3.0;
        drag.moved |= far(to.0, used.at.0) || far(to.1, used.at.1);
        if drag.moved {
            used.at = to;
        }
        drag.moved
    }

    /// Let go of it: it moves to the closest place beside the others.
    pub fn drop(&mut self) -> Option<Action> {
        let drag = self.drag.take()?;
        if drag.moved {
            displays::tidy(&mut self.plan, Some(drag.at));
        }
        Some(Action::Redraw)
    }

    /// Put a monitor at one side of the others with an arrow key.
    pub fn push(&mut self, at: usize, key: Key) -> bool {
        if self.left.is_some() {
            return false;
        }
        let others = self.plan.iter().enumerate().filter(|(i, _)| *i != at);
        let areas: Vec<Rect> = others.filter_map(|(_, d)| d.on).map(|u| u.area()).collect();
        let Some(used) = self
            .plan
            .get_mut(at)
            .and_then(|display| display.on.as_mut())
        else {
            return false;
        };
        let own = used.area();
        let left = areas.iter().map(|area| area.x).min();
        let top = areas.iter().map(|area| area.y).min();
        let right = areas.iter().map(|area| area.right()).max();
        let bottom = areas.iter().map(|area| area.bottom()).max();
        let (Some(left), Some(top), Some(right), Some(bottom)) = (left, top, right, bottom) else {
            return false;
        };
        used.at = match key {
            Key::Left => (left - own.width, top),
            Key::Right => (right, top),
            Key::Up => (left, top - own.height),
            Key::Down => (left, bottom),
            _ => return false,
        };
        displays::tidy(&mut self.plan, Some(at));
        true
    }

    /// A key for the name of a profile. `None` if none is being typed.
    pub fn key(&mut self, key: Key) -> Option<Option<Action>> {
        let naming = self.naming.as_mut()?;
        Some(match key {
            Key::Enter => self.activate(Hit::Store),
            Key::Escape => self.activate(Hit::Cancel),
            key => naming.key(key, Held::default()).then_some(Action::Redraw),
        })
    }

    fn no_room(&self) -> String {
        let (width, height) = self.plan.first().map_or((0, 0), |display| display.limit);
        format!("Za dużo: ten serwer ekranu mieści razem {width} × {height}.")
    }

    fn check_room(&mut self) {
        if !displays::has_room(&self.plan) {
            self.problem = Some(self.no_room());
        }
    }

    /// The question about a size was answered with yes.
    pub fn agree(&mut self) {
        let Some(question) = &mut self.asking else {
            return;
        };
        let typed = question
            .text
            .as_ref()
            .and_then(|text| timing::parse(text.as_str()));
        let Some((size, rate)) = typed else {
            question.problem = Some("Wpisz szerokość x wysokość, najmniej 320x200.".to_owned());
            return;
        };
        let at = self.chosen;
        let Some(display) = self.plan.get_mut(at) else {
            return;
        };
        if size.0 > display.limit.0 || size.1 > display.limit.1 {
            let (width, height) = display.limit;
            question.problem = Some(format!("Najwięcej na tym serwerze to {width} × {height}."));
            return;
        }
        self.asking = None;
        // One of the monitor's own is better, if it is as good as the same.
        let own = display.rates(size).into_iter();
        let own = own.min_by_key(|mode| mode.rate.abs_diff(rate * 1000));
        let own = own.filter(|mode| mode.rate.abs_diff(rate * 1000) < 1000);
        let mode = own.unwrap_or_else(|| Timing::new(size, rate, !display.analogue).mode());
        display.add(mode);
        if let Some(used) = &mut display.on {
            used.mode = mode;
        }
        // Being able to is no change yet.
        if let Some(now) = self.now.get_mut(at) {
            now.add(mode);
        }
        displays::tidy(&mut self.plan, None);
        self.check_room();
    }

    pub fn activate(&mut self, hit: Hit) -> Option<Action> {
        self.problem = None;
        let at = self.chosen;
        match hit {
            Hit::Monitor(at) | Hit::Which(at) => {
                self.chosen = at;
                self.all_sizes = false;
            }
            Hit::Discard => self.discard(),
            Hit::Apply => return Some(Action::ArrangeScreens),
            Hit::Restore => return Some(Action::RestoreScreens),
            Hit::Keep => return Some(Action::KeepScreens),
            Hit::On if self.current()?.on.is_none() => displays::turn_on(&mut self.plan, at),
            Hit::On => {
                if !displays::turn_off(&mut self.plan, at) {
                    self.problem = Some("Jeden ekran musi zostać włączony.".to_owned());
                }
            }
            Hit::Main => displays::make_primary(&mut self.plan, at),
            Hit::Show(how) if displays::shown(&self.plan) == Some(how) => {}
            Hit::Show(how) => {
                if displays::show(&mut self.plan, how) {
                    self.check_room();
                    // The settings below are about one that can be seen.
                    let on = self.plan.iter().position(|display| display.on.is_some());
                    self.chosen = on.unwrap_or(0);
                } else {
                    self.problem = Some("Ekrany nie mają wspólnej rozdzielczości.".to_owned());
                }
            }
            Hit::Size(width, height) if displays::is_mirrored(&self.plan) => {
                displays::mirror(&mut self.plan, Some((width, height)));
            }
            Hit::Size(width, height) => {
                let display = self.plan.get_mut(at)?;
                // The rate that the monitor prefers, if this size has it.
                let wanted = display.best.rate;
                let rates = display.rates((width, height)).into_iter();
                let mode = rates.min_by_key(|mode| mode.rate.abs_diff(wanted))?;
                display.on.as_mut()?.mode = mode;
                displays::tidy(&mut self.plan, None);
                self.check_room();
            }
            Hit::Custom => {
                let title = "Własna rozdzielczość".to_owned();
                let detail = "Na przykład 1920x1080 albo 1920x1080@75".to_owned();
                let size = self.current()?.on?.mode.size();
                let question = Question::new(title, detail, "Użyj", ());
                self.asking = Some(question.with_text(format!("{}x{}", size.0, size.1)));
            }
            Hit::MoreSizes => self.all_sizes = !self.all_sizes,
            Hit::Rate(rate) => {
                let mode = self.rates().into_iter().find(|mode| mode.rate == rate)?;
                self.plan.get_mut(at)?.on.as_mut()?.mode = mode;
            }
            Hit::Turn(turn) => {
                let display = self.plan.get(at)?;
                let (old, turn) = (display.on?.mode, *display.turns.get(turn)?);
                if !displays::rotate(&mut self.plan, at, turn) {
                    self.problem = Some(self.no_room());
                } else if self.plan[at].on.is_some_and(|used| used.mode != old) {
                    self.problem =
                        Some("Po obrocie mieści się tu tylko mniejsza rozdzielczość.".to_owned());
                }
            }
            Hit::Use(profile) => {
                let profile = self.profiles.named().nth(profile)?;
                let mut plan = self.now.clone();
                if profile.apply(&mut plan) {
                    self.plan = plan;
                    return Some(Action::ArrangeScreens);
                }
            }
            Hit::Remove(profile) => {
                let name = self.profiles.named().nth(profile)?.name.clone();
                self.profiles.remove(&name);
                return Some(Action::StoreProfiles);
            }
            Hit::Name => {
                let mut free = 1..;
                let taken = |name: &String| self.profiles.named().any(|p| p.name == *name);
                let name = free.find_map(|number| {
                    let name = format!("Układ {number}");
                    (!taken(&name)).then_some(name)
                });
                self.naming = Some(Text::new(name.unwrap_or_default()));
            }
            Hit::Cancel => self.naming = None,
            Hit::Store => {
                let name = self.naming.take()?.as_str().to_owned();
                if self.profiles.store(&name, &self.plan) {
                    return Some(Action::StoreProfiles);
                }
                self.problem = Some("Nie można zapisać profilu pod tą nazwą.".to_owned());
            }
        }
        Some(Action::Redraw)
    }

    // Drawing

    fn texts(&self, row: &Row) -> (String, String) {
        let current = self.current();
        let (name, hint) = match row {
            Row::Which => ("Ekran", String::new()),
            Row::Problem(problem) => return (problem.clone(), String::new()),
            Row::On => ("Włączony", String::new()),
            Row::Main => ("Główny ekran", "Z paskiem i dokiem".to_owned()),
            Row::Show => ("Pokazuj (Win + P)", String::new()),
            Row::Alone => (
                "Podłączony jest jeden ekran",
                "Z drugim wybierzesz: tylko 1, duplikuj, rozszerz, tylko 2. Także Win + P."
                    .to_owned(),
            ),
            Row::Sizes => {
                let best = current.map(|display| display.best);
                let hint = best.map(|best| format!("Zalecana {} × {}", best.width, best.height));
                ("Rozdzielczość", hint.unwrap_or_default())
            }
            Row::Rates => ("Odświeżanie", String::new()),
            Row::Turns => ("Obrót", String::new()),
            Row::Profile(at) => {
                let Some(profile) = self.profiles.named().nth(*at) else {
                    return Default::default();
                };
                let hint = if profile.is_used(&self.now) {
                    format!("Używany teraz: {}", profile.summary())
                } else if profile.fits(&self.now) {
                    profile.summary()
                } else {
                    format!(
                        "{} – podłącz ekrany, z którymi go zapisano",
                        profile.summary()
                    )
                };
                return (profile.name.clone(), hint);
            }
            Row::Store => (
                "Zapisz układ",
                "Rozdzielczości, obrót i położenie wczytasz potem jednym kliknięciem.".to_owned(),
            ),
            Row::Map => ("", String::new()),
        };
        (name.to_owned(), hint)
    }

    pub fn draw_row(
        &self,
        painter: &mut Painter,
        fonts: &mut Fonts,
        look: &Look,
        row: &Row,
        place: Place,
    ) {
        let Place { x, y, w, h } = place;
        let (left, middle) = (x + 14.0, y + h / 2.0);
        if *row == Row::Map {
            let hint = if self.plan.iter().filter(|d| d.on.is_some()).count() > 1 {
                "Przeciągnij ekrany tak, jak stoją na biurku."
            } else {
                ""
            };
            let center = x + w / 2.0;
            painter.centered(fonts, hint, center, y + h - 16.0, SMALL, look.muted);
            return;
        }
        if *row == Row::Store
            && let Some(name) = &self.naming
        {
            let used = 2.0 * (BUTTON.0 + GAP) + 28.0;
            let place = Place::new(left, middle - 17.0, (w - used).max(40.0), 34.0);
            self.naming_place.set(Some(place));
            let text = (Icon::Monitors, name, "Nazwa");
            field(painter, fonts, look, place, text, true);
            return;
        }
        let (name, hint) = self.texts(row);
        let chips = !self.choices(row).is_empty();
        let used = match row {
            _ if chips => w - NAME + 8.0,
            Row::Profile(_) => BUTTON.0 + 70.0,
            Row::Store => BUTTON.0 + 36.0,
            Row::Problem(_) => 28.0,
            _ => 78.0,
        };
        let room = (w - used).max(40.0);
        // Beside the first line of chips.
        let middle = if chips {
            y + GAP + CHIP.1 / 2.0
        } else {
            middle
        };
        let color = if matches!(row, Row::Problem(_)) {
            WARNING
        } else {
            TEXT
        };
        // The hint of chips lies below, where a second line has room.
        let below = chips && h > 2.0 * CHIP.1;
        if hint.is_empty() || (chips && !below) {
            painter.text_within(fonts, &name, left, middle, NORMAL, color, room);
        } else {
            let shift = if chips { 0.0 } else { 8.0 };
            let gap = if chips { 19.0 } else { 9.0 };
            painter.text_within(fonts, &name, left, middle - shift, NORMAL, color, room);
            painter.text_within(fonts, &hint, left, middle + gap, SMALL, look.muted, room);
        }
    }

    fn label(&self, hit: Hit) -> String {
        match hit {
            Hit::Which(at) => self.plan[at].label.clone(),
            Hit::Show(show) => project::name(show).to_owned(),
            Hit::Size(width, height) => format!("{width} × {height}"),
            Hit::MoreSizes if self.all_sizes => "Mniej".to_owned(),
            Hit::MoreSizes => format!("Wszystkie ({})", self.sizes().len()),
            Hit::Custom => "Własna…".to_owned(),
            Hit::Rate(one) => {
                let mode = self.rates().into_iter().find(|mode| mode.rate == one);
                mode.map(rate).unwrap_or_default()
            }
            Hit::Turn(at) => {
                let turns = self.current().map(|display| &display.turns);
                let turn = turns.and_then(|turns| turns.get(at));
                turn.map_or("", |turn| turn_name(*turn)).to_owned()
            }
            Hit::Discard => "Odrzuć".to_owned(),
            Hit::Apply => "Zastosuj".to_owned(),
            Hit::Use(_) => "Wczytaj".to_owned(),
            Hit::Restore => format!("Przywróć ({})", self.left.unwrap_or(0)),
            Hit::Keep => "Zachowaj".to_owned(),
            Hit::Name => "Zapisz…".to_owned(),
            Hit::Cancel => "Anuluj".to_owned(),
            Hit::Store => "Zapisz".to_owned(),
            Hit::Monitor(_) | Hit::On | Hit::Main | Hit::Remove(_) => String::new(),
        }
    }

    fn is_on(&self, hit: Hit) -> bool {
        let current = self.current();
        let used = current.and_then(|display| display.on);
        match hit {
            Hit::Which(at) | Hit::Monitor(at) => at == self.chosen,
            Hit::Show(show) => displays::shown(&self.plan) == Some(show),
            Hit::Size(width, height) => used.is_some_and(|u| u.mode.size() == (width, height)),
            Hit::Rate(rate) => used.is_some_and(|used| used.mode.rate == rate),
            Hit::Turn(at) => {
                let turn = current.and_then(|display| display.turns.get(at));
                used.is_some_and(|used| Some(&used.turn) == turn)
            }
            Hit::On => used.is_some(),
            Hit::Main => current.is_some_and(|display| display.primary),
            _ => false,
        }
    }

    pub fn draw_control(
        &self,
        painter: &mut Painter,
        fonts: &mut Fonts,
        look: &Look,
        (hit, place): (Hit, Place),
        touch: Touch,
    ) {
        let Place { x, y, w, h } = place;
        let (center, middle) = (x + w / 2.0, y + h / 2.0);
        let on = self.is_on(hit);
        match hit {
            Hit::Monitor(at) => self.draw_monitor(painter, fonts, look, at, place, touch),
            Hit::On | Hit::Main => {
                let back = if on { look.accent.into() } else { look.line };
                painter.rounded(x, y, w, h, h / 2.0, back);
                let knob = if on { x + w - 21.0 } else { x + 3.0 };
                painter.rounded(knob, y + 3.0, 18.0, 18.0, 9.0, TEXT);
                if touch.focus || touch.hover {
                    let ring = if touch.focus { TEXT.into() } else { look.line };
                    painter.outline(x - 3.0, y - 3.0, w + 6.0, h + 6.0, 15.0, ring);
                }
            }
            Hit::Remove(_) => {
                if touch.hover || touch.focus {
                    painter.rounded(x, y, w, h, 8.0, look.highlight);
                }
                if touch.focus {
                    painter.outline(x, y, w, h, 8.0, TEXT);
                }
                painter.icon(Icon::Trash, x + 8.0, y + 8.0, 16.0, look.muted);
            }
            Hit::Discard
            | Hit::Apply
            | Hit::Restore
            | Hit::Keep
            | Hit::Use(_)
            | Hit::Name
            | Hit::Cancel
            | Hit::Store => {
                let main = matches!(hit, Hit::Apply | Hit::Keep | Hit::Store);
                button(painter, fonts, look, &self.label(hit), place, main, touch);
            }
            hit => {
                if on {
                    painter.rounded(x, y, w, h, 7.0, look.accent);
                } else {
                    let back = if touch.hover {
                        look.line
                    } else {
                        look.highlight
                    };
                    painter.rounded(x, y, w, h, 7.0, back);
                }
                if touch.focus {
                    painter.outline(x, y, w, h, 7.0, TEXT);
                }
                let color = if on { look.accent.foreground() } else { TEXT };
                let style = if on { STRONG } else { NORMAL };
                let label = self.label(hit);
                word(
                    painter,
                    fonts,
                    &label,
                    (center, middle),
                    w - 12.0,
                    style,
                    color,
                );
            }
        }
    }

    fn draw_monitor(
        &self,
        painter: &mut Painter,
        fonts: &mut Fonts,
        look: &Look,
        at: usize,
        place: Place,
        touch: Touch,
    ) {
        let Place { x, y, w, h } = place;
        let display = &self.plan[at];
        let chosen = at == self.chosen;
        let back = if touch.hover {
            look.line
        } else {
            look.highlight
        };
        // Opaque, because one that is moved lies above others.
        painter.rounded(x, y, w, h, 6.0, look.solid);
        painter.rounded(x + 1.0, y + 1.0, w - 2.0, h - 2.0, 6.0, back);
        if display.primary && w > 24.0 {
            // Where the panel is.
            painter.rounded(x + 6.0, y + 5.0, w - 12.0, 4.0, 2.0, TEXT);
        }
        let ring = match (chosen, touch.focus) {
            (_, true) => TEXT.into(),
            (true, _) => look.accent.into(),
            _ => look.line,
        };
        painter.outline(x, y, w, h, 6.0, ring);
        if chosen {
            painter.outline(x + 1.0, y + 1.0, w - 2.0, h - 2.0, 5.0, ring);
        }
        let (center, middle) = (x + w / 2.0, y + h / 2.0);
        let mut text = |text: &str, middle: f32, style, color| {
            word(
                painter,
                fonts,
                text,
                (center, middle),
                w - 10.0,
                style,
                color,
            );
        };
        if let Some(used) = display.on {
            let size = format!("{} × {}", used.mode.width, used.mode.height);
            if h > 52.0 {
                text(&display.label, middle - 7.0, STRONG, TEXT);
                text(&size, middle + 11.0, SMALL, look.muted);
            } else {
                text(&display.label, middle + 2.0, SMALL, TEXT);
            }
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn sample(names: &[&str]) -> Vec<Display> {
        let sizes = [
            (1920, 1080),
            (1680, 1050),
            (1600, 900),
            (1440, 900),
            (1366, 768),
            (1280, 1024),
            (1280, 800),
            (1280, 720),
            (1024, 768),
            (800, 600),
        ];
        let mode = |(width, height), rate| Mode {
            width,
            height,
            rate,
        };
        let modes = sizes
            .iter()
            .flat_map(|size| [75_000, 59_940].map(|rate| mode(*size, rate)));
        let modes: Vec<Mode> = modes.collect();
        let display = |name: &&str| Display {
            name: (*name).to_owned(),
            id: (*name).to_owned(),
            label: format!("Ekran {name}"),
            best: modes[1],
            modes: modes.clone(),
            turns: Turn::ALL.to_vec(),
            limit: (16_384, 16_384),
            analogue: false,
            on: None,
            primary: false,
        };
        let mut all: Vec<Display> = names.iter().map(display).collect();
        displays::extend(&mut all);
        all
    }

    fn screens() -> Screens {
        Screens::new(sample(&["A", "B"]), Profiles::default())
    }

    fn places(screens: &Screens) -> Vec<(i32, i32)> {
        let used = screens.plan.iter().filter_map(|display| display.on);
        used.map(|used| used.at).collect()
    }

    #[test]
    fn an_own_size_can_be_typed() {
        let mut screens = screens();
        let mut answer = |text: &str| {
            screens.activate(Hit::Custom);
            if let Some(question) = &mut screens.asking {
                question.text = Some(Text::new(text));
            }
            screens.agree();
            let open = screens.asking.take().is_some();
            (open, screens.plan[0].on.unwrap().mode)
        };
        let before = answer("nonsense");
        assert!(before.0);
        assert_eq!(answer("20000x100"), before);
        let (open, mode) = answer("1504x846@50");
        assert!(!open && mode.size() == (1504, 846));
        assert!(mode.rate.abs_diff(50_000) < 500);
        assert!(screens.plan[0].modes.contains(&mode));
        assert!(screens.problem.is_none());
    }

    #[test]
    fn a_monitor_can_be_dragged_below() {
        let mut screens = screens();
        let map = Place::new(100.0, 50.0, 700.0, MAP);
        let (hit, place) = screens.controls(&Row::Map, map)[1];
        assert_eq!(hit, Hit::Monitor(1));
        let from = (place.x + 10.0, place.y + 10.0);
        screens.grab(1, from, map);
        assert!(!screens.drag((from.0 + 1.0, from.1)), "only a click");
        assert!(screens.drag((from.0 - place.w, from.1 + place.h)));
        assert_eq!(screens.drop(), Some(Action::Redraw));
        assert_eq!(places(&screens), [(0, 0), (0, 1080)]);
        assert!(screens.is_changed());
        screens.activate(Hit::Discard);
        assert!(!screens.is_changed());
        // With the keyboard.
        assert!(screens.push(1, Key::Left));
        assert_eq!(places(&screens), [(1920, 0), (0, 0)]);
    }

    #[test]
    fn choices_change_the_chosen_monitor() {
        let mut screens = screens();
        screens.activate(Hit::Which(1));
        screens.activate(Hit::Size(1280, 720));
        assert_eq!(screens.plan[1].on.unwrap().mode.rate, 59_940);
        screens.activate(Hit::Rate(75_000));
        screens.activate(Hit::Turn(1));
        screens.activate(Hit::Main);
        let used = screens.plan[1].on.unwrap();
        assert_eq!((used.area().width, used.area().height), (720, 1280));
        assert!(screens.plan[1].primary && !screens.plan[0].primary);
        screens.activate(Hit::On);
        assert!(screens.plan[1].on.is_none() && screens.plan[0].primary);
        screens.activate(Hit::Which(0));
        screens.activate(Hit::On);
        assert!(screens.plan[0].on.is_some());
        assert!(
            screens.groups()[0]
                .1
                .iter()
                .any(|row| matches!(row, Row::Problem(_)))
        );
        screens.activate(Hit::Show(Show::Mirror));
        assert!(displays::is_mirrored(&screens.plan));
        screens.activate(Hit::Size(1024, 768));
        assert!(displays::is_mirrored(&screens.plan));
        screens.activate(Hit::Show(Show::Extend));
        assert_eq!(places(&screens), [(0, 0), (1920, 0)]);
    }

    #[test]
    fn the_size_in_use_is_always_offered() {
        let mut screens = screens();
        assert_eq!(screens.offered().0.len(), FEW);
        screens.activate(Hit::Size(800, 600));
        assert!(screens.offered().0.contains(&(800, 600)));
        screens.activate(Hit::MoreSizes);
        assert_eq!(screens.offered().0.len(), 10);
        assert_eq!(screens.label(Hit::Rate(59_940)), "59,9 Hz");
        assert_eq!(screens.label(Hit::Rate(75_000)), "75 Hz");
    }

    #[test]
    fn a_profile_is_named_stored_and_used() {
        let mut screens = screens();
        screens.activate(Hit::Name);
        assert_eq!(screens.key(Key::Command('u')), Some(Some(Action::Redraw)));
        for c in "Dom".chars() {
            screens.key(Key::Character(c));
        }
        assert_eq!(screens.key(Key::Enter), Some(Some(Action::StoreProfiles)));
        assert_eq!(screens.key(Key::Enter), None);
        // It can be loaded, and changes nothing yet.
        let row = Place::new(0.0, 0.0, 500.0, LINE);
        assert_eq!(screens.controls(&Row::Profile(0), row).len(), 2);
        let mut now = screens.now.clone();
        displays::turn_off(&mut now, 1);
        screens.update(now);
        assert_eq!(screens.controls(&Row::Profile(0), row)[0].0, Hit::Use(0));
        assert_eq!(screens.activate(Hit::Use(0)), Some(Action::ArrangeScreens));
        assert_eq!(places(&screens), [(0, 0), (1920, 0)]);
        // While the question is open, nothing else can be used.
        screens.left = Some(9);
        assert!(!screens.is_usable(Hit::Size(800, 600)) && !screens.push(1, Key::Down));
        let answers = screens.bar(row);
        assert_eq!(answers.len(), 2);
        assert!(answers.iter().all(|(hit, _)| screens.is_usable(*hit)));
        screens.left = None;
        assert_eq!(
            screens.activate(Hit::Remove(0)),
            Some(Action::StoreProfiles)
        );
        assert_eq!(screens.profiles.named().count(), 0);
    }
}
