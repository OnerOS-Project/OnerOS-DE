//! Runs the real window manager on a private Xvfb and acts as its applications
//! and its user. Needs `Xvfb`, which the Nix shell provides.
#![allow(clippy::expect_used, clippy::unwrap_used)] // helpers miss the test exemption

use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

use x11rb::connection::Connection;
use x11rb::protocol::shape::{ConnectionExt as _, SK};
use x11rb::protocol::xproto::*;
use x11rb::protocol::xtest::ConnectionExt as _;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

const LEFT: u8 = 1;
const RIGHT: u8 = 3;
const TITLE: i16 = 32;
const BUTTON: i16 = 28;
const BORDER: i16 = 2;

const TAB: u32 = 0xff09;
const ESCAPE: u32 = 0xff1b;
const LEFT_KEY: u32 = 0xff51;
const RIGHT_KEY: u32 = 0xff53;
const UP: u32 = 0xff52;
const DOWN: u32 = 0xff54;
const F4: u32 = 0xffc1;
const SHIFT: u32 = 0xffe1;
const CONTROL: u32 = 0xffe3;
const ALT: u32 = 0xffe9;
const SUPER: u32 = 0xffeb;

type Geometry = (i16, i16, u16, u16);

/// Kills its process at the end of a test, also of a failed one.
struct Process(Child);

impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

struct Session {
    conn: RustConnection,
    root: Window,
    display: String,
    wm: Process,
    _server: Process,
}

fn start_wm(display: &str) -> Process {
    start_wm_with(display, &[])
}

fn start_wm_with(display: &str, arguments: &[&str]) -> Process {
    let mut child = Command::new(env!("CARGO_BIN_EXE_oneros-wm"))
        .args(arguments)
        .env("DISPLAY", display)
        .stderr(Stdio::piped())
        .spawn()
        .expect("start window manager");
    let mut line = String::new();
    let mut stderr = BufReader::new(child.stderr.take().unwrap());
    stderr.read_line(&mut line).unwrap();
    assert!(line.contains("ready"), "{line}");
    // Keep reading, so that messages never block it; show them on failure.
    std::thread::spawn(move || {
        stderr
            .lines()
            .map_while(Result::ok)
            .for_each(|l| eprintln!("{l}"))
    });
    Process(child)
}

impl Session {
    fn new() -> Self {
        let mut server = Command::new("Xvfb")
            .args([
                "-displayfd",
                "1",
                "-screen",
                "0",
                "1024x768x24",
                "-nolisten",
                "tcp",
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("start Xvfb; run the tests in the Nix shell");
        let mut number = String::new();
        BufReader::new(server.stdout.take().unwrap())
            .read_line(&mut number)
            .unwrap();
        let server = Process(server);
        let display = format!(":{}", number.trim());
        let (conn, screen) = x11rb::connect(Some(&display)).expect("connect");
        let root = conn.setup().roots[screen].root;
        let wm = start_wm(&display);
        Self {
            conn,
            root,
            display,
            wm,
            _server: server,
        }
    }

    fn restart_wm(&mut self) {
        self.wm.0.kill().unwrap();
        self.wm.0.wait().unwrap();
        self.wm = start_wm(&self.display);
    }

    fn atom(&self, name: &str) -> Atom {
        let cookie = self.conn.intern_atom(false, name.as_bytes()).unwrap();
        cookie.reply().unwrap().atom
    }

    fn set(&self, window: Window, property: &str, kind: AtomEnum, values: &[u32]) {
        let property = self.atom(property);
        self.conn
            .change_property32(PropMode::REPLACE, window, property, kind, values)
            .unwrap();
    }

    fn get(&self, window: Window, property: &str) -> Vec<u32> {
        let property = self.atom(property);
        self.conn
            .get_property(false, window, property, AtomEnum::ANY, 0, 64)
            .unwrap()
            .reply()
            .ok()
            .and_then(|r| r.value32().map(Iterator::collect))
            .unwrap_or_default()
    }

    fn create(&self, width: u16, height: u16) -> Window {
        let id = self.conn.generate_id().unwrap();
        let aux = CreateWindowAux::new();
        let class = WindowClass::INPUT_OUTPUT;
        self.conn
            .create_window(0, id, self.root, 0, 0, width, height, 0, class, 0, &aux)
            .unwrap();
        id
    }

    fn map(&self, window: Window) {
        self.conn.map_window(window).unwrap();
        self.conn.flush().unwrap();
    }

    /// A shown, active window.
    fn open(&self, width: u16, height: u16) -> Window {
        let window = self.create(width, height);
        self.map(window);
        self.wait_active(window);
        window
    }

    /// Wait until `read` gives `expected`.
    #[track_caller]
    fn wait<T: PartialEq + std::fmt::Debug>(&self, expected: T, read: impl Fn() -> T) {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let value = read();
            if value == expected {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "expected {expected:?}, still {value:?}"
            );
            sleep(Duration::from_millis(5));
        }
    }

    #[track_caller]
    fn wait_active(&self, window: Window) {
        self.wait((vec![window], true), || {
            let focus = self.conn.get_input_focus().unwrap().reply().unwrap().focus;
            let active = self.get(self.root, "_NET_ACTIVE_WINDOW");
            (active, focus == window || window == x11rb::NONE)
        });
    }

    /// Position on the screen and size of the content.
    fn geometry(&self, window: Window) -> Geometry {
        let size = self.conn.get_geometry(window).unwrap().reply().unwrap();
        let at = self
            .conn
            .translate_coordinates(window, self.root, 0, 0)
            .unwrap()
            .reply()
            .unwrap();
        (at.dst_x, at.dst_y, size.width, size.height)
    }

    fn visible(&self, window: Window) -> bool {
        let cookie = self.conn.get_window_attributes(window).unwrap();
        cookie.reply().unwrap().map_state == MapState::VIEWABLE
    }

    fn states(&self, window: Window) -> Vec<String> {
        self.get(window, "_NET_WM_STATE")
            .into_iter()
            .map(|a| {
                let name = self.conn.get_atom_name(a).unwrap().reply().unwrap().name;
                let name = String::from_utf8(name).unwrap();
                name.trim_start_matches("_NET_WM_STATE_").to_owned()
            })
            .collect()
    }

    /// The managed windows as the X server stacks them, bottom to top.
    fn stacking(&self) -> Vec<Window> {
        let tree = |w| self.conn.query_tree(w).unwrap().reply().unwrap().children;
        let known = self.get(self.root, "_NET_CLIENT_LIST");
        tree(self.root)
            .into_iter()
            .flat_map(|w| std::iter::once(w).chain(tree(w)))
            .filter(|w| known.contains(w))
            .collect()
    }

    fn message(&self, window: Window, kind: &str, data: [u32; 5]) {
        let event = ClientMessageEvent::new(32, window, self.atom(kind), data);
        let mask = EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY;
        self.conn.send_event(false, self.root, mask, event).unwrap();
        self.conn.flush().unwrap();
    }

    fn fake(&self, kind: u8, detail: u8, x: i16, y: i16) {
        self.conn
            .xtest_fake_input(kind, detail, 0, self.root, x, y, 0)
            .unwrap()
            .check()
            .unwrap();
    }

    fn point(&self, x: i16, y: i16) {
        self.fake(MOTION_NOTIFY_EVENT, 0, x, y);
    }

    fn press(&self, button: u8) {
        self.fake(BUTTON_PRESS_EVENT, button, 0, 0);
    }

    fn release(&self, button: u8) {
        self.fake(BUTTON_RELEASE_EVENT, button, 0, 0);
    }

    fn click(&self, x: i16, y: i16) {
        self.point(x, y);
        self.press(LEFT);
        self.release(LEFT);
    }

    fn drag(&self, button: u8, from: (i16, i16), by: (i16, i16)) {
        self.point(from.0, from.1);
        self.press(button);
        for step in 1..=4 {
            self.point(from.0 + by.0 * step / 4, from.1 + by.1 * step / 4);
        }
        self.release(button);
        // Until the window manager lets go of the pointer, it would take the next
        // press for part of this drag.
        self.wait(GrabStatus::SUCCESS, || {
            let (free, none, now) = (GrabMode::ASYNC, x11rb::NONE, x11rb::CURRENT_TIME);
            let events = EventMask::NO_EVENT;
            let cookie = self
                .conn
                .grab_pointer(false, self.root, events, free, free, none, none, now);
            cookie.unwrap().reply().unwrap().status
        });
        self.conn.ungrab_pointer(x11rb::CURRENT_TIME).unwrap();
        self.conn.sync().unwrap();
    }

    fn key(&self, keysym: u32, down: bool) {
        let setup = self.conn.setup();
        let (min, max) = (setup.min_keycode, setup.max_keycode);
        let map = self.conn.get_keyboard_mapping(min, max - min + 1).unwrap();
        let map = map.reply().unwrap();
        let index = map
            .keysyms
            .chunks(map.keysyms_per_keycode.into())
            .position(|k| k.contains(&keysym))
            .expect("key exists");
        let kind = if down {
            KEY_PRESS_EVENT
        } else {
            KEY_RELEASE_EVENT
        };
        self.fake(kind, min + index as u8, 0, 0);
    }

    fn tap(&self, keys: &[u32]) {
        for &key in keys {
            self.key(key, true);
        }
        for &key in keys.iter().rev() {
            self.key(key, false);
        }
    }

    fn center(&self, window: Window) -> (i16, i16) {
        let (x, y, width, height) = self.geometry(window);
        (x + width as i16 / 2, y + height as i16 / 2)
    }

    fn add_panel(&self) -> Window {
        let panel = self.create(1024, 32);
        let dock = self.atom("_NET_WM_WINDOW_TYPE_DOCK");
        self.set(panel, "_NET_WM_WINDOW_TYPE", AtomEnum::ATOM, &[dock]);
        let strut = [0, 0, 32, 0, 0, 0, 0, 0, 0, 1023, 0, 0];
        self.set(panel, "_NET_WM_STRUT_PARTIAL", AtomEnum::CARDINAL, &strut);
        self.map(panel);
        self.wait([0, 32, 1024, 736].repeat(4), || {
            self.get(self.root, "_NET_WORKAREA")
        });
        panel
    }
}

#[test]
fn windows_are_centred_focused_and_listed() {
    let s = Session::new();
    let one = s.open(400, 300);
    assert_eq!(s.geometry(one), (312, 249, 400, 300));
    let two = s.open(400, 300);
    assert_ne!(s.geometry(one), s.geometry(two));
    assert_eq!(s.get(s.root, "_NET_CLIENT_LIST"), [one, two]);
    assert_eq!(s.get(one, "_NET_FRAME_EXTENTS"), [2, 2, 32, 2]);

    let (x, y, ..) = s.geometry(one);
    s.click(x + 5, y + 5);
    s.wait_active(one);
    s.wait(vec![two, one], || s.stacking());

    s.conn.destroy_window(one).unwrap();
    s.wait_active(two);
    s.conn.unmap_window(two).unwrap();
    s.wait_active(x11rb::NONE);
    assert_eq!(s.get(two, "WM_STATE"), []);
}

#[test]
fn a_second_window_manager_refuses_to_start() {
    let s = Session::new();
    let output = Command::new(env!("CARGO_BIN_EXE_oneros-wm"))
        .env("DISPLAY", &s.display)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains("already running"));
}

#[test]
fn the_pointer_moves_and_resizes() {
    let s = Session::new();
    let w = s.open(400, 300);
    let (x, y, ..) = s.geometry(w);
    s.drag(LEFT, (x + 40, y - 12), (100, -80));
    s.wait((x + 100, y - 80, 400, 300), || s.geometry(w));
    // The title bar cannot leave the screen.
    s.drag(LEFT, (x + 140, y - 92), (0, 97 - y));
    s.wait((x + 100, TITLE, 400, 300), || s.geometry(w));

    let (x, y, ..) = s.geometry(w);
    s.drag(LEFT, (x + 401, y + 301), (60, 40));
    s.wait((x, y, 460, 340), || s.geometry(w));
    s.drag(LEFT, (x - 2, y + 100), (50, 70));
    s.wait((x + 50, y, 410, 340), || s.geometry(w));

    let (cx, cy) = s.center(w);
    s.key(ALT, true);
    s.drag(LEFT, (cx, cy), (-30, 45));
    s.wait((x + 20, y + 45, 410, 340), || s.geometry(w));
    let (cx, cy) = s.center(w);
    s.drag(RIGHT, (cx + 50, cy + 50), (20, 10));
    s.key(ALT, false);
    s.wait((x + 20, y + 45, 430, 350), || s.geometry(w));
}

#[test]
fn title_bar_buttons_work_on_release() {
    let s = Session::new();
    let w = s.open(400, 300);
    let floating = s.geometry(w);
    let button = |n: i16| {
        let frame = s.get(w, "_NET_FRAME_EXTENTS")[1] as i16;
        let (x, y, width, _) = s.geometry(w);
        let right = x + width as i16 + frame - 6;
        (right - BUTTON * n + BUTTON / 2, y - TITLE / 2)
    };
    let (x, y) = button(2);
    s.click(x, y);
    s.wait((0, TITLE, 1024, 736), || s.geometry(w));
    assert_eq!(s.states(w), ["MAXIMIZED_HORZ", "MAXIMIZED_VERT"]);
    let (x, y) = button(2);
    s.click(x, y);
    s.wait(floating, || s.geometry(w));

    // Letting go elsewhere takes a press back.
    let (x, y) = button(1);
    s.drag(LEFT, (x, y), (-100, 0));
    let (x, y) = button(3);
    s.click(x, y);
    s.wait(vec!["HIDDEN".to_owned()], || s.states(w));
    s.wait(false, || s.visible(w));
    assert_eq!(s.get(w, "WM_STATE")[0], 3);
    // Applications restore themselves by mapping their window.
    s.map(w);
    s.wait_active(w);
    assert_eq!(s.geometry(w), floating);
}

#[test]
fn double_click_maximizes_and_dragging_restores() {
    let s = Session::new();
    let w = s.open(400, 300);
    let (x, y, ..) = s.geometry(w);
    s.click(x + 50, y - 12);
    s.click(x + 50, y - 12);
    s.wait((0, TITLE, 1024, 736), || s.geometry(w));
    s.drag(LEFT, (512, 10), (0, 100));
    s.wait((400, 300), || {
        let (_, _, width, height) = s.geometry(w);
        (width, height)
    });
    s.wait(true, || {
        let (x, y, ..) = s.geometry(w);
        (308..=316).contains(&x) && y == 100 + TITLE
    });
}

#[test]
fn shortcuts_control_the_active_window() {
    let s = Session::new();
    let w = s.open(400, 300);
    let floating = s.geometry(w);
    s.tap(&[SUPER, UP]);
    s.wait((0, TITLE, 1024, 736), || s.geometry(w));
    s.tap(&[SUPER, u32::from(b'f')]);
    s.wait((0, 0, 1024, 768), || s.geometry(w));
    s.tap(&[SUPER, u32::from(b'f')]);
    s.tap(&[SUPER, UP]);
    s.wait(floating, || s.geometry(w));
    s.tap(&[SUPER, DOWN]);
    s.wait(false, || s.visible(w));
    s.tap(&[ALT, TAB]);
    s.wait_active(w);

    // Closing asks the application; it does not kill it.
    let delete = s.atom("WM_DELETE_WINDOW");
    s.set(w, "WM_PROTOCOLS", AtomEnum::ATOM, &[delete]);
    s.tap(&[ALT, F4]);
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(x11rb::protocol::Event::ClientMessage(e)) = s.conn.poll_for_event().unwrap() {
            assert_eq!(e.data.as_data32()[0], delete);
            break;
        }
        assert!(Instant::now() < deadline, "no request to close");
        sleep(Duration::from_millis(5));
    }
}

#[test]
fn alt_tab_follows_recent_use() {
    let s = Session::new();
    let (one, two, three) = (s.open(200, 100), s.open(200, 100), s.open(200, 100));
    s.tap(&[ALT, TAB]);
    s.wait_active(two);
    s.tap(&[ALT, TAB]);
    s.wait_active(three);

    s.key(ALT, true);
    s.tap(&[TAB]);
    s.tap(&[TAB]);
    s.wait(Some(one), || s.stacking().last().copied());
    assert_eq!(s.get(s.root, "_NET_ACTIVE_WINDOW"), [three]);
    s.tap(&[ESCAPE]);
    s.wait(Some(three), || s.stacking().last().copied());
    s.key(ALT, false);
    s.wait_active(three);

    s.tap(&[ALT, SHIFT, TAB]);
    s.wait_active(one);
}

#[test]
fn switching_goes_through_applications_and_their_windows() {
    let s = Session::new();
    let open = |class: &str| {
        let window = s.create(200, 100);
        let class = format!("{class}\0{class}\0");
        let (property, kind) = (AtomEnum::WM_CLASS, AtomEnum::STRING);
        s.conn
            .change_property8(PropMode::REPLACE, window, property, kind, class.as_bytes())
            .unwrap();
        s.map(window);
        s.wait_active(window);
        window
    };
    let (web, files, web2, files2) = (open("Web"), open("Files"), open("Web"), open("Files"));
    let switcher = || s.get(s.root, "_ONEROS_SWITCHER");
    // Applications, with the most recent window of each.
    s.key(ALT, true);
    s.tap(&[TAB]);
    s.wait(vec![0, 1, files2, web2], switcher);
    // The windows of the chosen one.
    s.tap(&[DOWN]);
    s.wait(vec![1, 0, web2, web], switcher);
    s.tap(&[RIGHT_KEY]);
    s.wait(vec![1, 1, web2, web], switcher);
    s.key(ALT, false);
    s.wait_active(web);
    s.wait(Vec::new(), switcher);
    // Super+Tab stays within the application.
    s.tap(&[SUPER, TAB]);
    s.wait_active(web2);
    s.tap(&[ALT, TAB]);
    s.wait_active(files2);
    s.tap(&[SUPER, TAB]);
    s.wait_active(files);
    // A click in the switcher ends it at once.
    s.key(ALT, true);
    s.tap(&[TAB]);
    s.wait(vec![0, 1, files, web2], switcher);
    s.message(web2, "_NET_ACTIVE_WINDOW", [2, 0, 0, 0, 0]);
    s.wait_active(web2);
    s.wait(Vec::new(), switcher);
    s.key(ALT, false);
    s.wait_active(web2);
}

#[test]
fn the_overview_is_left_to_the_panel() {
    let s = Session::new();
    s.open(200, 100);
    let events = ChangeWindowAttributesAux::new().event_mask(EventMask::STRUCTURE_NOTIFY);
    s.conn.change_window_attributes(s.root, &events).unwrap();
    for shortcut in [[CONTROL, ALT, TAB], [ALT, SUPER, TAB]] {
        shortcut.iter().for_each(|key| s.key(*key, true));
        let overview = s.atom("_ONEROS_OVERVIEW");
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(x11rb::protocol::Event::ClientMessage(e)) = s.conn.poll_for_event().unwrap()
                && e.type_ == overview
            {
                break;
            }
            assert!(Instant::now() < deadline, "no request");
            sleep(Duration::from_millis(5));
        }
        // The keyboard is free for the panel although the keys are still down.
        let (free, now) = (GrabMode::ASYNC, x11rb::CURRENT_TIME);
        let grab = s.conn.grab_keyboard(false, s.root, now, free, free);
        let status = grab.unwrap().reply().unwrap().status;
        assert_eq!(status, GrabStatus::SUCCESS);
        s.conn.ungrab_keyboard(now).unwrap();
        shortcut.iter().rev().for_each(|key| s.key(*key, false));
    }
}

#[test]
fn windows_snap_to_parts_of_the_screen() {
    let mut s = Session::new();
    let w = s.open(400, 300);
    let floating = s.geometry(w);
    // Half of 1024 pixels without three gaps of 8, less the frame.
    let left = (8 + BORDER, 8 + TITLE, 500 - 4, 752 - 34);
    s.tap(&[SUPER, LEFT_KEY]);
    s.wait(left, || s.geometry(w));
    // A request for another size waits, and a crash changes nothing.
    let aux = ConfigureWindowAux::new().width(100);
    s.conn.configure_window(w, &aux).unwrap();
    s.restart_wm();
    s.wait_active(w);
    s.wait(left, || s.geometry(w));
    s.tap(&[SUPER, UP]);
    s.wait((left.0, left.1, left.2, 372 - 34), || s.geometry(w));
    s.tap(&[SUPER, UP]);
    s.wait((0, TITLE, 1024, 736), || s.geometry(w));
    s.tap(&[SUPER, DOWN]);
    s.wait(floating, || s.geometry(w));

    // Dropped at the right edge, and taken away from there.
    let title = |at: Geometry| (at.0 + 50, at.1 - TITLE / 2);
    let from = title(s.geometry(w));
    s.drag(LEFT, from, (1023 - from.0, 0));
    let right = (516 + BORDER, left.1, left.2, left.3);
    s.wait(right, || s.geometry(w));
    let from = title(s.geometry(w));
    s.drag(LEFT, from, (-200, 100));
    let size = |g: Geometry| (g.2, g.3);
    s.wait(size(floating), || size(s.geometry(w)));
    // Written last. Killed before that, the next one would snap it again.
    s.wait(Some(0), || s.get(w, "_ONEROS_FLOATING").get(4).copied());

    // Turned off, windows can be dropped anywhere.
    let file = std::env::temp_dir().join(format!("oneros-wm-snap-{}", std::process::id()));
    std::fs::write(&file, "snapping = off\n").unwrap();
    s.wm.0.kill().unwrap();
    s.wm.0.wait().unwrap();
    s.wm = start_wm_with(&s.display, &["--appearance", file.to_str().unwrap()]);
    s.wait_active(w);
    let before = s.geometry(w);
    s.tap(&[SUPER, LEFT_KEY]);
    let from = title(before);
    s.drag(LEFT, from, (1023 - from.0, 0));
    s.wait(before.0 + 1023 - from.0, || s.geometry(w).0);
    assert_eq!(size(s.geometry(w)), size(floating));
    std::fs::remove_file(file).unwrap();
}

#[test]
fn workspaces_separate_windows() {
    let s = Session::new();
    let (one, two) = (s.open(400, 300), s.open(400, 300));
    s.tap(&[SUPER, SHIFT, u32::from(b'2')]);
    s.wait(false, || s.visible(two));
    s.wait_active(one);
    s.tap(&[SUPER, u32::from(b'2')]);
    s.wait_active(two);
    assert!(!s.visible(one));
    assert_eq!(s.get(two, "_NET_WM_DESKTOP"), [1]);
    assert_eq!(s.get(s.root, "_NET_CURRENT_DESKTOP"), [1]);
    // Being on another workspace is not the same as being minimized.
    assert!(s.states(one).is_empty());

    s.message(s.root, "_NET_CURRENT_DESKTOP", [2, 0, 0, 0, 0]);
    s.wait_active(x11rb::NONE);
    s.message(one, "_NET_ACTIVE_WINDOW", [2, 0, 0, 0, 0]);
    s.wait_active(one);
    s.message(s.root, "_NET_CURRENT_DESKTOP", [99, 0, 0, 0, 0]);
    s.message(two, "_NET_WM_DESKTOP", [0, 2, 0, 0, 0]);
    s.wait(true, || s.visible(two));
}

#[test]
fn panels_reserve_space_and_fullscreen_covers_them() {
    let s = Session::new();
    let w = s.open(400, 300);
    s.tap(&[SUPER, UP]);
    s.wait((0, TITLE, 1024, 736), || s.geometry(w));
    let panel = s.add_panel();
    s.wait((0, 32 + TITLE, 1024, 704), || s.geometry(w));
    assert_eq!(s.geometry(panel), (0, 0, 1024, 32));
    s.wait_active(w);
    assert_eq!(s.get(s.root, "_NET_CLIENT_LIST"), [w]);

    // Which of the two is on top where the panel is?
    let top_is_panel = || {
        s.point(500, 5);
        let pointer = s.conn.query_pointer(s.root).unwrap().reply().unwrap();
        pointer.child == panel
    };
    assert!(top_is_panel());
    let fullscreen = s.atom("_NET_WM_STATE_FULLSCREEN");
    s.message(w, "_NET_WM_STATE", [2, fullscreen, 0, 1, 0]);
    s.wait((0, 0, 1024, 768), || s.geometry(w));
    s.wait(false, top_is_panel);
    let other = s.open(200, 100);
    s.wait(true, top_is_panel);
    s.message(other, "_NET_CLOSE_WINDOW", [0; 5]);

    // `other` belongs to this connection, so it was not closed but killed along
    // with it. A new connection must find the panel's space released.
    let (conn, _) = x11rb::connect(Some(&s.display)).unwrap();
    let area = conn.intern_atom(false, b"_NET_WORKAREA").unwrap();
    let area = area.reply().unwrap().atom;
    s.wait(Some(0), || {
        let cookie = conn.get_property(false, s.root, area, AtomEnum::ANY, 0, 4);
        let reply = cookie.unwrap().reply().unwrap();
        reply.value32().and_then(|mut v| v.nth(1))
    });
}

#[test]
fn applications_can_ask_for_geometry_and_no_frame() {
    let s = Session::new();
    let w = s.open(400, 300);
    let aux = ConfigureWindowAux::new().x(50).y(60).width(500).height(200);
    s.conn.configure_window(w, &aux).unwrap();
    s.wait((50 + BORDER, 60 + TITLE, 500, 200), || s.geometry(w));
    // Requests that would put the title bar out of reach are corrected.
    let aux = ConfigureWindowAux::new().x(-9000).y(-9000);
    s.conn.configure_window(w, &aux).unwrap();
    s.wait(TITLE, || s.geometry(w).1);
    assert!(s.geometry(w).0 + 500 > 0);

    let plain = s.create(300, 200);
    let hints = [2, 0, 0, 0, 0];
    s.set(plain, "_MOTIF_WM_HINTS", AtomEnum::CARDINAL, &hints);
    s.map(plain);
    s.wait_active(plain);
    assert_eq!(s.get(plain, "_NET_FRAME_EXTENTS"), [0; 4]);
    assert_eq!(s.geometry(plain), (362, 284, 300, 200));
}

#[test]
fn gtk_windows_with_their_own_title_get_the_line() {
    let s = Session::new();
    let open = |shadow: u32| {
        let w = s.create(300, 200);
        s.set(w, "_MOTIF_WM_HINTS", AtomEnum::CARDINAL, &[2, 0, 0, 0, 0]);
        s.set(w, "_GTK_THEME_VARIANT", AtomEnum::CARDINAL, &[0]);
        s.set(w, "_GTK_FRAME_EXTENTS", AtomEnum::CARDINAL, &[shadow; 4]);
        let kind = s.atom("_NET_WM_WINDOW_TYPE_NORMAL");
        s.set(w, "_NET_WM_WINDOW_TYPE", AtomEnum::ATOM, &[kind]);
        s.map(w);
        s.wait_active(w);
        w
    };
    let w = open(0);
    assert_eq!(s.get(w, "_NET_FRAME_EXTENTS"), [BORDER as u32; 4]);
    let (x, y, ..) = s.geometry(w);
    // The corners are cut off, the edge resizes.
    let frame = s.conn.query_tree(w).unwrap().reply().unwrap().parent;
    let kind = SK::BOUNDING;
    let shape = s.conn.shape_get_rectangles(frame, kind).unwrap();
    assert!(shape.reply().unwrap().rectangles.len() > 8);
    s.drag(LEFT, (x + 150, y - 1), (0, -40));
    s.wait((x, y - 40, 300, 240), || s.geometry(w));
    // Maximized, nothing is left around it.
    let states = ["HORZ", "VERT"].map(|s| format!("_NET_WM_STATE_MAXIMIZED_{s}"));
    let [a, b] = states.map(|name| s.atom(&name));
    s.message(w, "_NET_WM_STATE", [1, a, b, 0, 0]);
    s.wait(vec![0; 4], || s.get(w, "_NET_FRAME_EXTENTS"));
    // GTK does not always say in time what it is.
    let late = s.create(300, 200);
    let kind = s.atom("_NET_WM_WINDOW_TYPE_NORMAL");
    s.set(
        late,
        "_MOTIF_WM_HINTS",
        AtomEnum::CARDINAL,
        &[2, 0, 0, 0, 0],
    );
    s.set(late, "_NET_WM_WINDOW_TYPE", AtomEnum::ATOM, &[kind]);
    s.map(late);
    s.wait_active(late);
    assert_eq!(s.get(late, "_NET_FRAME_EXTENTS"), [0; 4]);
    s.set(late, "_GTK_THEME_VARIANT", AtomEnum::CARDINAL, &[0]);
    s.wait(vec![BORDER as u32; 4], || s.get(late, "_NET_FRAME_EXTENTS"));
    // With a shadow, a line around it would be in the wrong place.
    assert_eq!(s.get(open(20), "_NET_FRAME_EXTENTS"), [0; 4]);
}

#[test]
fn menus_of_applications_get_round_corners() {
    let s = Session::new();
    let open = |kind: Option<&str>| {
        let menu = s.conn.generate_id().unwrap();
        let aux = CreateWindowAux::new().override_redirect(1);
        let class = WindowClass::INPUT_OUTPUT;
        s.conn
            .create_window(0, menu, s.root, 10, 10, 120, 80, 0, class, 0, &aux)
            .unwrap();
        if let Some(kind) = kind {
            let kind = s.atom(kind);
            s.set(menu, "_NET_WM_WINDOW_TYPE", AtomEnum::ATOM, &[kind]);
        }
        s.conn.map_window(menu).unwrap();
        menu
    };
    let rows = |window| {
        let kind = SK::BOUNDING;
        let shape = s.conn.shape_get_rectangles(window, kind).unwrap();
        let rows = shape.reply().unwrap().rectangles;
        (rows.len() > 4, rows.iter().map(|r| r.width).max())
    };
    let other = open(None);
    let menu = open(Some("_NET_WM_WINDOW_TYPE_POPUP_MENU"));
    s.wait((true, Some(120)), || rows(menu));
    let aux = ConfigureWindowAux::new().width(200);
    s.conn.configure_window(menu, &aux).unwrap();
    s.wait((true, Some(200)), || rows(menu));
    assert_eq!(rows(other), (false, Some(120)));
}

#[test]
fn dialogs_are_centred_on_their_parent_and_stay_above() {
    let s = Session::new();
    let parent = s.open(400, 300);
    let (x, y, ..) = s.geometry(parent);
    s.drag(LEFT, (x + 40, y - 12), (100, 90));
    s.wait(x + 100, || s.geometry(parent).0);
    let dialog = s.create(200, 100);
    s.set(dialog, "WM_TRANSIENT_FOR", AtomEnum::WINDOW, &[parent]);
    s.map(dialog);
    s.wait_active(dialog);
    let ((px, py), (dx, dy)) = (s.center(parent), s.center(dialog));
    assert!((px - dx).abs() <= 1 && (py - dy).abs() <= 1);
    s.message(parent, "_NET_ACTIVE_WINDOW", [2, 0, 0, 0, 0]);
    s.wait_active(parent);
    s.wait(vec![parent, dialog], || s.stacking());
}

#[test]
fn everything_survives_a_crash() {
    let mut s = Session::new();
    let windows = [(); 4].map(|()| s.open(400, 300));
    let [floating, maximized, minimized, elsewhere] = windows;
    let (x, y, ..) = s.geometry(floating);
    s.message(elsewhere, "_NET_WM_DESKTOP", [1, 2, 0, 0, 0]);
    s.message(minimized, "WM_CHANGE_STATE", [3, 0, 0, 0, 0]);
    s.wait_active(maximized);
    s.tap(&[SUPER, UP]);
    s.wait((0, TITLE, 1024, 736), || s.geometry(maximized));
    s.message(floating, "_NET_ACTIVE_WINDOW", [2, 0, 0, 0, 0]);
    s.wait_active(floating);
    s.drag(LEFT, (x + 40, y - 12), (-100, 50));
    s.wait((x - 100, y + 50, 400, 300), || s.geometry(floating));
    let read =
        |s: &Session| windows.map(|w| (s.visible(w), s.states(w), s.get(w, "_ONEROS_FLOATING")));
    // The drag's result is written a moment after the window has moved.
    s.wait(u32::from((x - 100 - BORDER).cast_unsigned()), || {
        s.get(floating, "_ONEROS_FLOATING")[0]
    });
    let (before, order) = (read(&s), s.stacking());

    s.restart_wm();
    s.wait_active(floating);
    s.wait(before, || read(&s));
    assert_eq!(s.stacking(), order);
    assert_eq!(s.geometry(floating), (x - 100, y + 50, 400, 300));
    s.message(maximized, "_NET_ACTIVE_WINDOW", [2, 0, 0, 0, 0]);
    s.wait_active(maximized);
    s.tap(&[SUPER, UP]);
    s.wait((400, 300), || {
        let (_, _, width, height) = s.geometry(maximized);
        (width, height)
    });
}

#[test]
fn hostile_properties_do_no_harm() {
    let mut s = Session::new();
    let w = s.create(1, 1);
    let max = u32::MAX;
    s.set(w, "WM_NORMAL_HINTS", AtomEnum::WM_SIZE_HINTS, &[max; 18]);
    s.set(w, "_ONEROS_FLOATING", AtomEnum::CARDINAL, &[max >> 1; 4]);
    s.set(w, "_NET_WM_DESKTOP", AtomEnum::CARDINAL, &[max]);
    s.set(w, "WM_TRANSIENT_FOR", AtomEnum::WINDOW, &[w]);
    s.map(w);
    s.wait_active(w);
    for kind in ["_NET_WM_STATE", "_NET_WM_DESKTOP", "_NET_WM_MOVERESIZE"] {
        s.message(w, kind, [max; 5]);
        s.message(max, kind, [max; 5]);
    }
    let aux = ConfigureWindowAux::new().x(32767).y(32767).width(65535);
    s.conn.configure_window(w, &aux).unwrap();
    s.key(ALT, true);
    s.drag(RIGHT, (10, 10), (700, 700));
    s.key(ALT, false);
    let next = s.open(200, 100);
    assert!(s.visible(next));
    assert!(s.wm.0.try_wait().unwrap().is_none());
}

#[test]
fn an_idle_window_manager_never_wakes_up() {
    let s = Session::new();
    let w = s.open(400, 300);
    let status = format!("/proc/{}/status", s.wm.0.id());
    let switches = || {
        let text = std::fs::read_to_string(&status).unwrap();
        let line = text.lines().find(|l| l.starts_with("voluntary_ctxt"));
        line.map(str::to_owned)
    };
    // Corners get their last look about a second after a window appears.
    sleep(Duration::from_millis(1500));
    let before = switches();
    // Moving the pointer over the content concerns only the application.
    let (x, y) = s.center(w);
    s.point(x, y);
    sleep(Duration::from_millis(100));
    let entered = switches();
    for step in 0..50 {
        s.point(x + step, y);
    }
    sleep(Duration::from_secs(1));
    assert_eq!(switches(), entered);
    assert_eq!(entered, before);
}

#[test]
fn transparent_parts_are_cut_off() {
    let s = Session::new();
    let screen = &s.conn.setup().roots[0];
    let depth = screen.allowed_depths.iter().find(|d| d.depth == 32);
    let visual = depth.unwrap().visuals[0].visual_id;
    let colormap = s.conn.generate_id().unwrap();
    s.conn
        .create_colormap(ColormapAlloc::NONE, colormap, s.root, visual)
        .unwrap();
    let create = |popup: bool| {
        let window = s.conn.generate_id().unwrap();
        let aux = CreateWindowAux::new()
            .colormap(colormap)
            .border_pixel(0)
            .background_pixel(0)
            .override_redirect(u32::from(popup));
        let class = WindowClass::INPUT_OUTPUT;
        s.conn
            .create_window(
                32, window, s.root, 600, 400, 100, 80, 0, class, visual, &aux,
            )
            .unwrap();
        window
    };
    let draw = |window: Window, color: u32, area: (i16, i16, u16, u16)| {
        let gc = s.conn.generate_id().unwrap();
        let aux = CreateGCAux::new().foreground(color);
        s.conn.create_gc(gc, window, &aux).unwrap();
        let (x, y, width, height) = area;
        let area = Rectangle {
            x,
            y,
            width,
            height,
        };
        s.conn.poly_fill_rectangle(window, gc, &[area]).unwrap();
        s.conn.flush().unwrap();
    };
    let shape = |window: Window| {
        let cookie = s.conn.shape_get_rectangles(window, SK::BOUNDING).unwrap();
        let rows = cookie.reply().unwrap().rectangles;
        let rows = rows.iter().map(|r| (r.x, r.y, r.width, r.height));
        rows.collect::<Vec<_>>()
    };

    // A menu with a shadow around it.
    let menu = create(true);
    let pixel = || {
        let format = ImageFormat::Z_PIXMAP;
        let cookie = s.conn.get_image(format, s.root, 650, 440, 1, 1, u32::MAX);
        cookie.unwrap().reply().unwrap().data[..3].to_vec()
    };
    let screen_color = ChangeWindowAttributesAux::new().background_pixel(0x0012_3456);
    s.conn
        .change_window_attributes(s.root, &screen_color)
        .unwrap();
    s.conn.clear_area(false, s.root, 0, 0, 0, 0).unwrap();
    let below = pixel();
    assert_eq!(below, [0x56, 0x34, 0x12]);
    // Let the window manager see the new window, as toolkits do.
    sleep(Duration::from_millis(100));
    s.map(menu);
    // Not black before it has drawn itself.
    for _ in 0..20 {
        assert_eq!(pixel(), below);
        sleep(Duration::from_millis(2));
    }
    draw(menu, 0x4000_0000, (0, 0, 100, 80));
    draw(menu, 0xffff_ffff, (10, 5, 80, 60));
    s.wait(vec![(10, 5, 80, 60)], || shape(menu));
    s.wait(vec![255; 3], pixel);
    // It starts afresh with another size.
    let aux = ConfigureWindowAux::new().width(200);
    s.conn.configure_window(menu, &aux).unwrap();
    s.wait(vec![(0, 0, 200, 80)], || shape(menu));
    draw(menu, 0xffff_ffff, (10, 5, 180, 60));
    s.wait(vec![(10, 5, 180, 60)], || shape(menu));
    s.conn.unmap_window(menu).unwrap();
    s.wait(vec![(0, 0, 200, 80)], || shape(menu));

    // A window without a frame of ours.
    let window = create(false);
    s.set(
        window,
        "_MOTIF_WM_HINTS",
        AtomEnum::CARDINAL,
        &[2, 0, 0, 0, 0],
    );
    s.map(window);
    s.wait_active(window);
    draw(window, 0xffff_ffff, (0, 8, 100, 72));
    let frame = s.conn.query_tree(window).unwrap().reply().unwrap().parent;
    s.wait(vec![(0, 8, 100, 72)], || shape(frame));
}

#[test]
fn frames_can_be_large_small_or_none() {
    let mut s = Session::new();
    let file = std::env::temp_dir().join(format!("oneros-frames-{}", std::process::id()));
    std::fs::write(&file, "frames = large\n").unwrap();
    s.wm.0.kill().unwrap();
    s.wm.0.wait().unwrap();
    s.wm = start_wm_with(&s.display, &["--appearance", file.to_str().unwrap()]);
    let window = s.open(400, 300);
    s.wait_active(window);
    let extents = || s.get(window, "_NET_FRAME_EXTENTS");
    let choose = |frames: &str| {
        std::fs::write(&file, format!("frames = {frames}\n")).unwrap();
        s.message(s.root, "_ONEROS_APPEARANCE_CHANGED", [0; 5]);
    };
    s.wait(vec![2, 2, 32, 2], extents);
    let content = s.geometry(window);
    choose("small");
    s.wait(vec![1, 1, 24, 1], extents);
    assert_eq!(s.geometry(window), content, "only the frame changes");
    choose("none");
    s.wait(vec![0, 0, 32, 0], extents);
    s.wait(content, || s.geometry(window));
    let (x, y, width, height) = content;
    let pixel = |x: i16, y: i16| {
        let format = ImageFormat::Z_PIXMAP;
        let cookie = s.conn.get_image(format, s.root, x, y, 1, 1, u32::MAX);
        cookie.unwrap().reply().unwrap().data[..3].to_vec()
    };
    // The title bar reaches the edge, and the corner is still round.
    let bar = pixel(x + 40, y - 30);
    s.wait(bar.clone(), || pixel(x, y - 16));
    assert_ne!(pixel(x, y - 32), bar);

    // Without a line, the edges can still be grabbed from outside, also after
    // the window was maximized.
    for _ in 0..2 {
        s.message(
            window,
            "_NET_WM_STATE",
            [
                2,
                s.atom("_NET_WM_STATE_MAXIMIZED_VERT"),
                s.atom("_NET_WM_STATE_MAXIMIZED_HORZ"),
                0,
                0,
            ],
        );
        s.conn.sync().unwrap();
        sleep(Duration::from_millis(100));
    }
    s.wait(content, || s.geometry(window));
    s.drag(LEFT, (x + width as i16 + 2, y + 150), (50, 0));
    s.wait((x, y, width + 50, height), || s.geometry(window));
    choose("large");
    s.wait(vec![2, 2, 32, 2], extents);
    std::fs::remove_file(&file).unwrap();
}

#[test]
fn programs_are_started_for_the_panel() {
    let s = Session::new();
    let file = std::env::temp_dir().join(format!("oneros-launch-{}", std::process::id()));
    let panel = s.create(10, 10);
    let kind = s.atom("_ONEROS_LAUNCH");
    let script = format!("echo $PPID > {0}.new && mv {0}.new {0}", file.display());
    let request = format!("3\0sh\0-c\0{script}\0");
    // A broken request before it does no harm.
    for data in ["7\0x\0", &request] {
        s.conn
            .change_property8(PropMode::APPEND, panel, kind, kind, data.as_bytes())
            .unwrap();
        s.message(panel, "_ONEROS_LAUNCH", [0; 5]);
        s.wait(0, || {
            let any = AtomEnum::ANY;
            let read = s.conn.get_property(false, panel, kind, any, 0, 1).unwrap();
            read.reply().unwrap().value_len
        });
    }
    s.wait(true, || file.exists());
    let parent = std::fs::read_to_string(&file).unwrap();
    std::fs::remove_file(&file).unwrap();
    assert_eq!(parent.trim(), s.wm.0.id().to_string());
}
