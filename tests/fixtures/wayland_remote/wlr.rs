use super::super::hyprland::tests::{Output, layout as place};
use super::*;
use crate::control::HeldInputState;
use std::collections::HashMap;
use std::io::Write;
use std::os::unix::net::UnixListener;
use std::sync::atomic::{AtomicBool, Ordering};

type Call = (u16, Vec<u32>);

/// What a virtual keyboard was asked to do. The first number counts the
/// keyboards in the order they were created.
#[derive(Clone, Debug, PartialEq)]
enum Typed {
    Keymap(usize),
    Key(usize, u32, u32),
    Modifiers(usize, u32),
    Destroy(usize),
}
use Typed::{Destroy, Key, Keymap, Modifiers};

/// Just enough compositor for virtual input. Every request to the pointer is
/// logged as `(opcode, arguments)`.
#[derive(Clone)]
struct Compositor {
    log: Arc<Mutex<Vec<Call>>>,
    typed: Arc<Mutex<Vec<Typed>>>,
    /// Keep requests unanswered, like a compositor that is stuck in a frame.
    stalled: Arc<AtomicBool>,
    closed: Arc<AtomicBool>,
    globals: Vec<(&'static str, u32)>,
}

const ABSOLUTE: u16 = 1;
const BUTTON: u16 = 2;
const AXIS: u16 = 3;
const FRAME: u16 = 4;
const AXIS_SOURCE: u16 = 5;
const AXIS_DISCRETE: u16 = 7;
const DESTROY: u16 = 8;

impl Compositor {
    fn new() -> Self {
        Self {
            log: Arc::default(),
            typed: Arc::default(),
            stalled: Arc::default(),
            closed: Arc::default(),
            globals: vec![
                ("zwlr_virtual_pointer_manager_v1", 2),
                ("zwp_virtual_keyboard_manager_v1", 1),
                ("wl_seat", 9),
            ],
        }
    }

    fn connect(&self) -> Connection {
        let (client, server) = UnixStream::pair().unwrap();
        let this = self.clone();
        std::thread::spawn(move || this.serve(server));
        Connection::from_socket(client).unwrap()
    }

    fn sender(&self) -> Sender {
        let connection = self.connect();
        Sender::start(move || Ok(connection)).unwrap()
    }

    fn serve(&self, mut stream: UnixStream) {
        stream
            .set_read_timeout(Some(Duration::from_millis(2)))
            .unwrap();
        let mut objects = HashMap::from([(1, "display")]);
        let mut input = Vec::new();
        let mut waiting: Vec<u32> = Vec::new();
        let mut keyboards = Vec::new();
        loop {
            if !self.stalled.load(Ordering::SeqCst) {
                for callback in waiting.drain(..) {
                    // wl_callback.done
                    let _ = stream.write_all(&words(&[callback, 12 << 16, 0]));
                }
            }
            if self.closed.load(Ordering::SeqCst) {
                return;
            }
            let mut chunk = [0; 4096];
            match stream.read(&mut chunk) {
                Ok(0) => return,
                Ok(n) => input.extend_from_slice(&chunk[..n]),
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => continue,
                Err(_) => return,
            }
            while input.len() >= 8 {
                let word = |i: usize| u32::from_ne_bytes(input[i..i + 4].try_into().unwrap());
                let (object, header) = (word(0), word(4));
                let (size, opcode) = ((header >> 16) as usize, header as u16);
                if input.len() < size {
                    break;
                }
                let args: Vec<u32> = (8..size).step_by(4).map(word).collect();
                input.drain(..size);
                match (objects[&object], opcode) {
                    ("display", 0) => waiting.push(args[0]),
                    ("display", 1) => {
                        objects.insert(args[0], "registry");
                        for (name, (interface, version)) in self.globals.iter().enumerate() {
                            let mut text = [interface.as_bytes(), &[0]].concat();
                            let length = text.len() as u32;
                            text.resize(text.len().next_multiple_of(4), 0);
                            let size = 8 + 4 + 4 + text.len() as u32 + 4;
                            let mut event = words(&[args[0], size << 16, name as u32, length]);
                            event.extend(text);
                            event.extend(version.to_ne_bytes());
                            stream.write_all(&event).unwrap();
                        }
                    }
                    ("registry", 0) => {
                        let interface = self.globals[args[0] as usize].0;
                        objects.insert(*args.last().unwrap(), interface);
                    }
                    ("zwlr_virtual_pointer_manager_v1", 0) => {
                        objects.insert(args[1], "pointer");
                    }
                    ("zwp_virtual_keyboard_manager_v1", 0) => {
                        objects.insert(args[1], "keyboard");
                        // An id can be used again after its object is gone.
                        keyboards.push(args[1]);
                    }
                    ("keyboard", _) => {
                        let index = keyboards.iter().rposition(|id| *id == object).unwrap();
                        self.typed.lock().unwrap().push(match (opcode, &args[..]) {
                            // The descriptor travels outside the message.
                            (0, [1, _size]) => Keymap(index),
                            (1, [_time, code, state]) => Key(index, *code, *state),
                            (2, [depressed, 0, 0, 0]) => Modifiers(index, *depressed),
                            (3, []) => Destroy(index),
                            other => panic!("unexpected keyboard request {other:?}"),
                        });
                    }
                    ("pointer", _) => self.log.lock().unwrap().push((opcode, args)),
                    other => panic!("unexpected request {other:?}"),
                }
            }
        }
    }

    fn typed(&self) -> Vec<Typed> {
        std::mem::take(&mut *self.typed.lock().unwrap())
    }

    /// Requests without their timestamps, frames included.
    fn take(&self) -> Vec<Call> {
        let mut log = std::mem::take(&mut *self.log.lock().unwrap());
        for (opcode, args) in &mut log {
            if matches!(*opcode, ABSOLUTE | BUTTON | AXIS | AXIS_DISCRETE) {
                args.remove(0);
            }
        }
        log
    }
}

fn words(words: &[u32]) -> Vec<u8> {
    words.iter().flat_map(|w| w.to_ne_bytes()).collect()
}

fn wait_for(what: &str, done: impl Fn() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(5), "{what}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

const LEFT: RemoteHeld = RemoteHeld::Button(MouseButton::Left);

fn button(code: u32, state: u32) -> Call {
    (BUTTON, vec![code, state])
}

fn frame() -> Call {
    (FRAME, vec![])
}

#[tokio::test]
async fn every_event_is_one_acknowledged_frame() {
    let compositor = Compositor::new();
    let sender = compositor.sender();
    let fixed = |v: i32| (v * 256) as u32;
    for (event, expected) in [
        (
            Notify::Motion(0.25, 1.),
            vec![(ABSOLUTE, vec![25_000, 100_000, 100_000, 100_000])],
        ),
        (Notify::Down(LEFT), vec![button(0x110, 1)]),
        (Notify::Up(LEFT), vec![button(0x110, 0)]),
        (
            Notify::Down(RemoteHeld::Button(MouseButton::Right)),
            vec![button(0x111, 1)],
        ),
        (
            Notify::Up(RemoteHeld::Button(MouseButton::Middle)),
            vec![button(0x112, 0)],
        ),
        (
            Notify::Wheel(1),
            vec![
                (AXIS_SOURCE, vec![0]),
                (AXIS, vec![0, fixed(15)]),
                (AXIS_DISCRETE, vec![0, fixed(15), 1]),
            ],
        ),
        (
            Notify::Wheel(-1),
            vec![
                (AXIS_SOURCE, vec![0]),
                (AXIS, vec![0, fixed(-15)]),
                (AXIS_DISCRETE, vec![0, fixed(-15), u32::MAX]),
            ],
        ),
    ] {
        sender.notify(event).await.unwrap().unwrap();
        // The answer implies that the compositor has read the whole frame.
        let mut expected = expected;
        expected.push(frame());
        assert_eq!(compositor.take(), expected, "{event:?}");
    }
    assert_eq!(compositor.take(), []);
    drop(sender);
    wait_for("the device is destroyed", || {
        compositor.take() == [(DESTROY, vec![])]
    });
}

#[tokio::test]
async fn a_late_answer_never_acknowledges_the_next_event() {
    let compositor = Compositor::new();
    let sender = compositor.sender();
    compositor.stalled.store(true, Ordering::SeqCst);
    let start = Instant::now();
    let down = sender.notify(Notify::Down(LEFT)).await.unwrap();
    assert!(matches!(down, Err(DesktopError::Backend(_))));
    let up = sender.notify(Notify::Up(LEFT)).await.unwrap();
    assert!(up.is_err());
    // One stalled event and its release share the 100 ms bound.
    assert!(start.elapsed() >= EVENT_LIMIT * 2);
    assert!(start.elapsed() < Duration::from_millis(100));
    // Both answers arrive now. The next event still waits for its own.
    compositor.stalled.store(false, Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(20));
    compositor.stalled.store(true, Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(20));
    assert!(sender.notify(Notify::Wheel(1)).await.unwrap().is_err());
    compositor.stalled.store(false, Ordering::SeqCst);
    sender.notify(Notify::Up(LEFT)).await.unwrap().unwrap();
}

#[test]
fn a_missing_protocol_or_a_silent_compositor_is_refused() {
    let mut compositor = Compositor::new();
    let globals = compositor.globals.clone();
    for missing in 0..globals.len() {
        compositor.globals = globals.clone();
        let (name, _) = compositor.globals.remove(missing);
        let connection = compositor.connect();
        let error = Sender::start(move || Ok(connection)).err().unwrap();
        assert!(matches!(error, DesktopError::Unavailable(e) if e == format!("{name} is missing")));
    }
    compositor.globals = globals;
    compositor.stalled.store(true, Ordering::SeqCst);
    let connection = compositor.connect();
    let error = Sender::start(move || Ok(connection)).err().unwrap();
    assert!(matches!(error, DesktopError::Unavailable(e) if e.contains("in time")));
}

/// Answers `j/cursorpos` and nothing else.
fn cursor_at(position: Arc<Mutex<(i32, i32)>>) -> (Arc<Hyprland>, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("s");
    let listener = UnixListener::bind(&path).unwrap();
    std::thread::spawn(move || {
        while let Ok((mut stream, _)) = listener.accept() {
            let mut request = [0; 64];
            let size = stream.read(&mut request).unwrap_or(0);
            assert_eq!(&request[..size], b"j/cursorpos");
            let (x, y) = *position.lock().unwrap();
            let _ = write!(stream, r#"{{"x": {x}, "y": {y}}}"#);
        }
    });
    (Arc::new(Hyprland::new(path, &[])), dir)
}

struct Rig {
    driver: remote::InputDriver,
    compositor: Compositor,
    health: watch::Sender<MonitorHealth>,
    cursor: Arc<Mutex<(i32, i32)>>,
    _dir: tempfile::TempDir,
}

fn rig(layout: &[WaylandMonitor]) -> Rig {
    let compositor = Compositor::new();
    let cursor = Arc::new(Mutex::new((0, 0)));
    let (hyprland, dir) = cursor_at(cursor.clone());
    let (health, rx) = watch::channel(MonitorHealth::Live);
    let evidence = WaylandEvidence {
        compositor_authorized: true,
        pointer_verified: true,
        release_verified: true,
        live_takeover: Some(InterventionCapability {
            source: InterventionSource::Evdev,
            relinquishment_bound: Duration::from_millis(100),
        }),
        ..Default::default()
    };
    let session = Session::run(hyprland, rx, evidence, compositor.sender()).unwrap();
    session.remote.set_layout(Some(layout));
    Rig {
        driver: session.driver(Arc::default()),
        compositor,
        health,
        cursor,
        _dir: dir,
    }
}

fn laptop() -> Vec<WaylandMonitor> {
    place(&[("eDP-1", (0, 0), (1600, 1000), (1920, 1200), 1.2)])
}

#[test]
fn a_move_is_verified_before_anything_is_pressed() {
    let rig = rig(&laptop());
    // Pixel (960, 600) is logical (800.4, 500.4).
    *rig.cursor.lock().unwrap() = (800, 500);
    rig.driver.move_to(960, 600).unwrap();
    assert_eq!(
        rig.compositor.take(),
        [(ABSOLUTE, vec![50_026, 50_042, EXTENT, EXTENT]), frame()]
    );
    assert_eq!(
        rig.driver.pointer().unwrap(),
        Some((960, 600, false, false))
    );
    for (at, allowed) in [
        ((801, 499), true),
        ((802, 500), false),
        ((800, 498), false),
        ((0, 0), false),
    ] {
        *rig.cursor.lock().unwrap() = at;
        assert_eq!(rig.driver.move_to(960, 600).is_ok(), allowed, "{at:?}");
    }
    assert!(matches!(
        rig.driver.move_to(1920, 600),
        Err(DesktopError::InvalidInput(_))
    ));
    // The cursor stopped somewhere else, so there is no position to report.
    *rig.cursor.lock().unwrap() = (-1, 0);
    assert_eq!(rig.driver.pointer().unwrap(), None);
}

fn chord(driver: &remote::InputDriver, keys: &[&str]) {
    for key in keys {
        driver.key(key, true).unwrap();
    }
    for key in keys.iter().rev() {
        driver.key(key, false).unwrap();
    }
}

#[test]
fn shortcuts_send_the_full_modifier_mask_and_end_with_none() {
    let rig = rig(&laptop());
    assert_eq!(rig.compositor.typed(), [Keymap(0)]);
    chord(&rig.driver, &["Ctrl", "Shift", "Tab"]);
    assert_eq!(
        rig.compositor.typed(),
        [
            Modifiers(0, 0),
            Key(0, 29, 1),
            Modifiers(0, 4),
            Modifiers(0, 4),
            Key(0, 42, 1),
            Modifiers(0, 5),
            Modifiers(0, 5),
            Key(0, 15, 1),
            Key(0, 15, 0),
            Key(0, 42, 0),
            Modifiers(0, 4),
            Key(0, 29, 0),
            Modifiers(0, 0),
        ]
    );
    for (name, code, mask) in [("alt", 56, 8), ("super", 125, 64)] {
        chord(&rig.driver, &[name, "1"]);
        assert_eq!(
            rig.compositor.typed(),
            [
                Modifiers(0, 0),
                Key(0, code, 1),
                Modifiers(0, mask),
                Modifiers(0, mask),
                Key(0, 2, 1),
                Key(0, 2, 0),
                Key(0, code, 0),
                Modifiers(0, 0),
            ]
        );
    }
    // Shift belongs to the character and leaves with it. Ctrl stays.
    chord(&rig.driver, &["ctrl", "?"]);
    assert_eq!(
        rig.compositor.typed(),
        [
            Modifiers(0, 0),
            Key(0, 29, 1),
            Modifiers(0, 4),
            Modifiers(0, 5),
            Key(0, 53, 1),
            Key(0, 53, 0),
            Modifiers(0, 4),
            Key(0, 29, 0),
            Modifiers(0, 0),
        ]
    );
    assert!(rig.driver.remote.held_inputs().clear());
}

#[test]
fn a_new_character_gets_a_new_keyboard_and_a_known_one_does_not() {
    let rig = rig(&laptop());
    rig.compositor.typed();
    let tap = |ch: &str| {
        chord(&rig.driver, &[ch]);
        rig.compositor.typed()
    };
    assert_eq!(
        tap("\u{e9}"),
        [Keymap(1), Modifiers(1, 0), Key(1, 2, 1), Key(1, 2, 0)]
    );
    assert_eq!(tap("a"), [Modifiers(0, 0), Key(0, 30, 1), Key(0, 30, 0)]);
    assert_eq!(tap("\u{e9}"), [Modifiers(1, 0), Key(1, 2, 1), Key(1, 2, 0)]);
    // The old keyboard goes only after the new one is ready.
    assert_eq!(
        tap("\u{754c}"),
        [
            Keymap(2),
            Destroy(1),
            Modifiers(2, 0),
            Key(2, 3, 1),
            Key(2, 3, 0)
        ]
    );
    assert_eq!(tap("\u{e9}"), [Modifiers(2, 0), Key(2, 2, 1), Key(2, 2, 0)]);
}

#[test]
fn text_characters_and_held_keys_never_mix() {
    let rig = rig(&laptop());
    rig.compositor.typed();
    for (held, refused) in [("ctrl", "\u{e9}"), ("\u{e9}", "a"), ("1", "!")] {
        rig.driver.key(held, true).unwrap();
        rig.compositor.typed();
        let error = rig.driver.key(refused, true).unwrap_err();
        assert!(matches!(&error, DesktopError::InvalidInput(_)));
        assert!(!rig.driver.key_needs_release(refused));
        assert_eq!(rig.compositor.typed(), []);
        rig.driver.key(held, false).unwrap();
        assert!(rig.driver.remote.held_inputs().clear());
    }
}

#[test]
fn text_with_an_emoji_is_refused_before_the_first_character() {
    let rig = rig(&laptop());
    rig.compositor.typed();
    rig.driver.check_text("ab \u{e9}\u{754c}\u{2705}").unwrap();
    for result in [
        rig.driver.check_text("ab \u{1f980}"),
        rig.driver.key("\u{1f980}", true),
    ] {
        assert!(matches!(result, Err(DesktopError::InvalidInput(_))));
    }
    assert!(rig.driver.check_text("ab\n").is_err());
    assert!(rig.driver.remote.held_inputs().clear());
    assert_eq!(rig.compositor.typed(), []);
}

#[tokio::test]
async fn a_late_key_release_is_retried_without_its_modifier() {
    let compositor = Compositor::new();
    let sender = compositor.sender();
    let (ctrl, a) = (RemoteHeld::Keycode(29), RemoteHeld::Keysym(0x61));
    sender.notify(Notify::Down(ctrl)).await.unwrap().unwrap();
    compositor.typed();
    compositor.stalled.store(true, Ordering::SeqCst);
    assert!(sender.notify(Notify::Up(ctrl)).await.unwrap().is_err());
    compositor.stalled.store(false, Ordering::SeqCst);
    sender.notify(Notify::Down(a)).await.unwrap().unwrap();
    sender.notify(Notify::Up(a)).await.unwrap().unwrap();
    sender.notify(Notify::Up(ctrl)).await.unwrap().unwrap();
    // Nothing is left to release.
    sender.notify(Notify::Up(ctrl)).await.unwrap().unwrap();
    assert_eq!(
        compositor.typed(),
        [
            Key(0, 29, 0),
            Modifiers(0, 0),
            Modifiers(0, 0),
            Key(0, 30, 1),
            Key(0, 30, 0),
            Key(0, 29, 0),
        ]
    );
}

#[test]
fn losing_the_monitor_releases_a_held_shortcut() {
    let rig = rig(&laptop());
    rig.driver.key("ctrl", true).unwrap();
    rig.driver.key("a", true).unwrap();
    rig.compositor.typed();
    rig.health.send_replace(MonitorHealth::Lost);
    wait_for("release", || rig.driver.remote.held_inputs().clear());
    assert_eq!(
        rig.compositor.typed(),
        [Key(0, 30, 0), Key(0, 29, 0), Modifiers(0, 0)]
    );
    assert!(rig.driver.key("a", true).is_err());
    assert_eq!(rig.compositor.typed(), []);
}

#[test]
fn a_keymap_is_sent_whole_and_cannot_be_changed() {
    let (mut file, size) = sealed("keymap").unwrap();
    assert_eq!(size, 7);
    let mut text = Vec::new();
    std::io::Seek::rewind(&mut file).unwrap();
    file.read_to_end(&mut text).unwrap();
    assert_eq!(text, b"keymap\0");
    assert!(file.write_all(b"x").is_err());
    assert!(file.set_len(0).is_err());
}

#[test]
fn losing_the_monitor_mid_drag_releases_and_blocks_input() {
    let rig = rig(&laptop());
    rig.driver.button(MouseButton::Left, true).unwrap();
    let live = rig.driver.pointer().unwrap().unwrap();
    assert!(live.2 && !live.3);
    rig.compositor.take();
    rig.health.send_replace(MonitorHealth::Lost);
    let start = Instant::now();
    wait_for("release", || rig.driver.remote.held_inputs().clear());
    assert!(start.elapsed() < Duration::from_millis(100));
    assert_eq!(rig.compositor.take(), [button(0x110, 0), frame()]);
    assert!(!rig.driver.caps().input_injection);
    assert!(rig.driver.move_to(960, 600).is_err());
    assert!(rig.driver.button(MouseButton::Left, true).is_err());
    assert!(rig.driver.wheel(1).is_err());
    assert_eq!(rig.compositor.take(), []);
}

#[test]
fn a_lost_layout_blocks_input_until_the_next_observation() {
    let rig = rig(&laptop());
    rig.driver.remote.set_layout(None);
    assert!(!rig.driver.caps().input_injection);
    assert!(rig.driver.monitors().is_err());
    assert!(rig.driver.move_to(960, 600).is_err());
    assert!(rig.driver.button(MouseButton::Left, true).is_err());
    assert_eq!(rig.compositor.take(), []);
    rig.driver.remote.set_layout(Some(&laptop()));
    assert!(rig.driver.caps().input_injection);
}

#[test]
fn dropping_the_desktop_releases_before_it_disconnects() {
    let rig = rig(&laptop());
    rig.driver.button(MouseButton::Right, true).unwrap();
    rig.compositor.take();
    let (compositor, remote) = (rig.compositor.clone(), rig.driver.remote.clone());
    // Another epoch still uses the pointer. Losing the monitor would release too.
    let (kept, _health) = (rig.driver.clone(), rig.health.clone());
    drop(rig);
    assert!(!remote.held_inputs().clear());
    assert_eq!(compositor.take(), []);
    drop(kept);
    assert!(remote.held_inputs().clear());
    wait_for("the device is destroyed", || {
        compositor.log.lock().unwrap().len() == 3
    });
    assert_eq!(
        compositor.take(),
        [button(0x111, 0), frame(), (DESTROY, vec![])]
    );
}

#[test]
fn a_lost_connection_ends_input_and_keeps_the_button_reported() {
    let rig = rig(&laptop());
    rig.driver.button(MouseButton::Left, true).unwrap();
    rig.compositor.closed.store(true, Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(20));
    assert!(rig.driver.wheel(1).is_err());
    wait_for("input ends", || !rig.driver.caps().input_injection);
    let held = rig.driver.remote.held_inputs();
    assert_eq!(held.state, HeldInputState::ReleasePending);
}

#[test]
fn pixels_map_onto_every_layout_and_back() {
    let layouts: [&[Output]; 7] = [
        &[("A", (0, 0), (1920, 1080), (1920, 1080), 1.)],
        &[("A", (0, 0), (1600, 1000), (1920, 1200), 1.2)],
        &[
            ("A", (0, 0), (1536, 864), (1920, 1080), 1.25),
            ("B", (1536, 0), (1920, 1080), (1920, 1080), 1.),
        ],
        // Left of and above the primary.
        &[
            ("A", (0, 0), (1600, 1000), (1920, 1200), 1.2),
            ("B", (-2560, -440), (2560, 1440), (3840, 2160), 1.5),
        ],
        &[
            ("A", (0, 0), (1600, 1000), (1920, 1200), 1.2),
            ("B", (100, -1080), (1920, 1080), (1920, 1080), 1.),
        ],
        // Rotated, so its pixels are portrait as well.
        &[
            ("A", (0, 0), (2560, 1440), (3840, 2160), 1.5),
            ("B", (2560, -300), (1080, 1920), (1080, 1920), 1.),
        ],
        &[("A", (0, 0), (960, 540), (1920, 1080), 2.)],
    ];
    for outputs in layouts {
        let monitors = place(outputs);
        let all = logical_union(&monitors).unwrap();
        for monitor in &monitors {
            let Rect {
                x,
                y,
                width,
                height,
            } = monitor.info.bounds;
            let (right, bottom) = (x + width as i32 - 1, y + height as i32 - 1);
            for pixel in [
                (x, y),
                (right, y),
                (x, bottom),
                (right, bottom),
                (x + 1, y + 1),
                (x + width as i32 / 2, y + height as i32 / 2),
                (x + 701, y + 333),
            ] {
                let at = hyprland::logical_point(&monitors, pixel).unwrap();
                // What Hyprland makes of the fraction that is sent.
                let land = |v: f64, from: i32, len: u32| {
                    let sent = ((v - f64::from(from)) / f64::from(len) * 1e5).round();
                    assert!((0. ..=1e5).contains(&sent));
                    f64::from(from) + sent / 1e5 * f64::from(len)
                };
                let landed = (land(at.0, all.x, all.width), land(at.1, all.y, all.height));
                assert!((landed.0 - at.0).abs() < 0.03 && (landed.1 - at.1).abs() < 0.03);
                let cursor = (landed.0.floor() as i32, landed.1.floor() as i32);
                assert!(monitor.logical.contains(cursor.0, cursor.1), "{pixel:?}");
                // Close enough for Calm, which allows less than 3 pixels.
                let back = hyprland::pixel_at(&monitors, cursor).unwrap();
                let (dx, dy) = (back.0.abs_diff(pixel.0), back.1.abs_diff(pixel.1));
                assert!(dx <= 1 && dy <= 1, "{pixel:?} came back as {back:?}");
            }
        }
        let outside = (i32::MIN, 0);
        assert_eq!(hyprland::logical_point(&monitors, outside), None);
        assert_eq!(hyprland::pixel_at(&monitors, outside), None);
    }
}

/// Runs in a child process, because the settings read the environment.
#[test]
fn only_both_settings_on_hyprland_open_a_pointer() {
    const NAME: &str =
        "desktop::wayland::wlr::tests::only_both_settings_on_hyprland_open_a_pointer";
    const CHILD: &str = "DESKDIVE_WLR_SETTINGS";
    if let Ok(case) = std::env::var(CHILD) {
        let on = |c| case.contains(c);
        let desktop = WaylandDesktop::with_settings(&crate::config::ControlSettings {
            wayland_input: on('i'),
            wayland_monitor: on('m'),
            ..Default::default()
        })
        .unwrap();
        assert_eq!(
            desktop.held_inputs().is_some(),
            on('i') && on('m') && on('s')
        );
        // The evdev monitor has not started, so nothing may be injected yet.
        assert!(!desktop.capabilities().input_injection);
        desktop.monitor.send_replace(MonitorHealth::Live);
        assert_eq!(
            desktop.capabilities().input_injection,
            on('i') && on('m') && on('s')
        );
        assert!(!desktop.capabilities().keyboard_confirmation && !desktop.supports_hold());
        return;
    }
    let screen = r#"[{"name":"DP-1","x":0,"y":0,"width":64,"height":32,"scale":1,"transform":0}]"#;
    let other = screen.replace("DP-1", "DP-2");
    // s: the socket keeps describing the same screen as the capture.
    for case in ["", "i", "m", "im", "ims", "is", "ms"] {
        let dir = tempfile::tempdir().unwrap();
        let compositor = Compositor::new();
        let wayland = UnixListener::bind(dir.path().join("wayland-test")).unwrap();
        let server = compositor.clone();
        std::thread::spawn(move || {
            while let Ok((stream, _)) = wayland.accept() {
                let server = server.clone();
                std::thread::spawn(move || server.serve(stream));
            }
        });
        let instance = dir.path().join("hypr/test");
        std::fs::create_dir_all(&instance).unwrap();
        let hyprland = UnixListener::bind(instance.join(".socket.sock")).unwrap();
        let later = if case.contains('s') { screen } else { &other }.to_owned();
        let mut screens = vec![later, screen.to_owned()];
        std::thread::spawn(move || {
            while let Ok((mut stream, _)) = hyprland.accept() {
                let mut request = [0; 64];
                let size = stream.read(&mut request).unwrap_or(0);
                let reply = match &request[..size] {
                    b"j/monitors" if screens.len() > 1 => screens.pop().unwrap(),
                    b"j/monitors" => screens[0].clone(),
                    b"j/cursorpos" => r#"{"x":1,"y":1}"#.into(),
                    other => panic!("{}", String::from_utf8_lossy(other)),
                };
                let _ = stream.write_all(reply.as_bytes());
            }
        });
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .env_clear()
            .env("TMPDIR", std::env::temp_dir())
            .env("XDG_RUNTIME_DIR", dir.path())
            .env("WAYLAND_DISPLAY", "wayland-test")
            .env("HYPRLAND_INSTANCE_SIGNATURE", "test")
            .env(CHILD, case)
            .args(["--exact", NAME, "--test-threads=1", "-q"])
            .status()
            .unwrap();
        assert!(status.success(), "{case:?}");
    }
}

/// Moves the real pointer and clicks. Run it in a nested Hyprland with one
/// harmless window. The evdev monitor is only claimed to be live.
#[tokio::test]
#[ignore]
async fn live_pointer_reaches_a_native_window() {
    use crate::control::ActionPacing::{Calm, Fast, Standard};
    let desktop = WaylandDesktop::with_settings(&crate::config::ControlSettings {
        wayland_input: true,
        wayland_monitor: true,
        ..Default::default()
    })
    .unwrap();
    desktop.monitor.send_replace(MonitorHealth::Live);
    assert!(desktop.capabilities().input_injection);
    let step = std::env::var("DESKDIVE_LIVE_STEP").unwrap_or_default();
    let frame = desktop.observe(Default::default()).await.unwrap();
    let bounds = frame.bounds;
    let window = frame.active_window.as_ref().unwrap().bounds.unwrap();
    println!("desktop {bounds:?} window {window:?}");
    let input = desktop.input_driver().unwrap();
    if step == "hold" {
        let center = (
            window.x + window.width as i32 / 2,
            window.y + window.height as i32 / 2,
        );
        input.move_to(center.0, center.1).unwrap();
        input.button(MouseButton::Left, true).unwrap();
        println!("holding");
        std::thread::sleep(Duration::from_secs(60));
        return;
    }
    let mut times = Vec::new();
    // Every corner of every monitor, without a press.
    for m in &frame.monitors {
        let b = m.bounds;
        for (x, y) in [
            (b.x, b.y),
            (b.x + b.width as i32 - 1, b.y),
            (b.x, b.y + b.height as i32 - 1),
            (b.x + b.width as i32 - 1, b.y + b.height as i32 - 1),
            (b.x + b.width as i32 / 3, b.y + b.height as i32 / 3),
        ] {
            let start = Instant::now();
            input.move_to(x, y).unwrap();
            times.push(start.elapsed());
            let (px, py, ..) = input.pointer().unwrap().unwrap();
            println!("{} ({x}, {y}) -> ({px}, {py})", m.id);
            assert!(px.abs_diff(x) <= 2 && py.abs_diff(y) <= 2);
        }
    }
    times.sort();
    println!(
        "verified move: median {:?} max {:?}",
        times[times.len() / 2],
        times[times.len() - 1]
    );
    let foreground = desktop.window_identity(&frame).unwrap();
    let inside = |fx: f64, fy: f64| {
        (
            window.x + (f64::from(window.width) * fx) as i32,
            window.y + (f64::from(window.height) * fy) as i32,
        )
    };
    let norm = |(x, y)| NormPoint::from_pixel(bounds, x, y).unwrap();
    let (a, b) = (inside(0.25, 0.25), inside(0.75, 0.6));
    let corner = (
        window.x + window.width as i32 - 2,
        window.y + window.height as i32 - 2,
    );
    let click = |at, button, count| Primitive::Click {
        point: norm(at),
        button,
        count,
    };
    for (at, primitive, pacing) in [
        (a, click(a, MouseButton::Left, 1), Standard),
        (b, click(b, MouseButton::Right, 1), Calm),
        (b, click(b, MouseButton::Middle, 1), Fast),
        (a, click(a, MouseButton::Left, 2), Fast),
        (
            (window.x, window.y),
            click((window.x, window.y), MouseButton::Left, 1),
            Fast,
        ),
        (corner, click(corner, MouseButton::Left, 1), Fast),
        (
            a,
            Primitive::Drag {
                from: norm(a),
                to: norm(b),
                button: MouseButton::Left,
            },
            Standard,
        ),
        (
            b,
            Primitive::Scroll {
                target: norm(b),
                delta: -3,
            },
            Standard,
        ),
        (
            b,
            Primitive::Scroll {
                target: norm(b),
                delta: 2,
            },
            Standard,
        ),
    ] {
        let binding = desktop.binding().reference;
        let hit = desktop.hit_window(at, &foreground);
        assert_eq!(hit.as_ref(), Some(&foreground), "{at:?}");
        let target = TargetBinding {
            observation: ObservationRef {
                surface_id: binding.surface_id,
                observation_id: frame.observation_id.try_into().unwrap(),
            },
            evidence: SurfaceEvidence {
                binding,
                topology_revision: 1,
                layout_revision: 1,
                source_revision: 0,
                foreground: Some(foreground.clone()),
                geometry: desktop.window_geometry(frame.observation_id),
                hit,
            },
            anchor: Some(at),
        };
        println!(
            "window pixel {:?}: {primitive:?}",
            (at.0 - window.x, at.1 - window.y)
        );
        <dyn DesktopBackend>::with_target(
            target,
            tokio::time::Instant::now() + Duration::from_secs(5),
            Arc::new(AtomicBool::new(false)),
            desktop.apply_paced(
                frame.observation_id,
                primitive,
                pacing,
                CancellationToken::new(),
            ),
        )
        .await
        .unwrap();
        assert!(desktop.held_inputs().unwrap().clear());
    }
}

/// Types into the focused window. Run it in a nested Hyprland.
/// `DESKDIVE_LIVE_STEPS` is a JSON list of `{"text": ".."}`, `{"key": [..]}`,
/// `{"hold": [..]}`, `{"sleep_ms": 5}` and `{"cancel_ms": 5, "text": ".."}`.
#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn live_typing_reaches_a_native_window() {
    let desktop = WaylandDesktop::with_settings(&crate::config::ControlSettings {
        wayland_input: true,
        wayland_monitor: true,
        wayland_passthrough_layers: vec!["omarchy-notifications".into()],
        ..Default::default()
    })
    .unwrap();
    desktop.monitor.send_replace(MonitorHealth::Live);
    assert!(desktop.capabilities().input_injection);
    let steps = std::env::var("DESKDIVE_LIVE_STEPS").unwrap();
    let steps: Vec<serde_json::Value> = serde_json::from_str(&steps).unwrap();
    for step in steps {
        let keys = |name: &str| -> Option<Vec<String>> {
            serde_json::from_value(step.get(name)?.clone()).unwrap()
        };
        if let Some(hold) = keys("hold") {
            let input = desktop.input_driver().unwrap();
            for key in &hold {
                input.key(key, true).unwrap();
            }
            println!("holding");
            std::thread::sleep(Duration::from_secs(30));
            return;
        }
        if let Some(pause) = step["sleep_ms"].as_u64() {
            tokio::time::sleep(Duration::from_millis(pause)).await;
            continue;
        }
        let primitive = match keys("key") {
            Some(chord) => Primitive::Key { chord },
            None => Primitive::Text(step["text"].as_str().unwrap().into()),
        };
        let frame = desktop.observe(Default::default()).await.unwrap();
        let binding = desktop.binding().reference;
        let target = TargetBinding {
            observation: ObservationRef {
                surface_id: binding.surface_id,
                observation_id: frame.observation_id.try_into().unwrap(),
            },
            evidence: SurfaceEvidence {
                binding,
                topology_revision: 1,
                layout_revision: 1,
                source_revision: 0,
                foreground: desktop.window_identity(&frame),
                geometry: desktop.window_geometry(frame.observation_id),
                hit: None,
            },
            anchor: None,
        };
        let token = CancellationToken::new();
        let cancel = step["cancel_ms"].as_u64();
        if let Some(after) = cancel {
            let token = token.clone();
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(after)).await;
                token.cancel();
            });
        }
        let start = Instant::now();
        let result = <dyn DesktopBackend>::with_target(
            target,
            tokio::time::Instant::now() + Duration::from_secs(30),
            Arc::new(AtomicBool::new(false)),
            desktop.apply_paced(
                frame.observation_id,
                primitive,
                crate::control::ActionPacing::Fast,
                token,
            ),
        )
        .await;
        println!("step: {:?} after {:?}", result, start.elapsed());
        assert_eq!(result.is_err(), cancel.is_some());
        if cancel.is_some() {
            desktop.release_all_inputs().await.unwrap();
        }
        assert!(desktop.held_inputs().unwrap().clear());
    }
}

/// Hold a button until a person touches a real device, three times. Run it in
/// a nested Hyprland with read access to `/dev/input`.
#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn live_takeover_releases_a_held_button() {
    use futures::StreamExt;
    let desktop = WaylandDesktop::with_settings(&crate::config::ControlSettings {
        wayland_input: true,
        wayland_monitor: true,
        ..Default::default()
    })
    .unwrap();
    assert!(!desktop.capabilities().input_injection);
    let mut events = desktop.events();
    assert!(desktop.capabilities().input_injection, "no evdev access");
    let input = desktop.input_driver().unwrap();
    for round in 1..=3 {
        // Let go of everything first. The key that started this also counts.
        while tokio::time::timeout(Duration::from_secs(1), events.next())
            .await
            .is_ok()
        {}
        input.button(MouseButton::Left, true).unwrap();
        println!("{round}/3: button held. Move the TrackPoint or press a key now.");
        let event = events.next().await.unwrap().unwrap();
        desktop.release_all_inputs().await.unwrap();
        let mut now: libc::timespec = unsafe { std::mem::zeroed() };
        // SAFETY: the pointer addresses one writable timespec.
        assert_eq!(
            unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut now) },
            0
        );
        let now = now.tv_sec as u32 * 1000 + now.tv_nsec as u32 / 1_000_000;
        // Both are whole milliseconds of the monotonic clock.
        let took = now.wrapping_sub(event.server_time_ms.unwrap());
        println!("{round}/3: {:?} -> released after {took} ms", event.kind);
        assert!(desktop.held_inputs().unwrap().clear());
        assert!(took <= 100);
    }
}

/// Type a long text until a person touches a real device, three times. Run it
/// in a nested Hyprland with read access to `/dev/input`. `DESKDIVE_LIVE_LOG`
/// is the file that the focused window writes its input to.
#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn live_takeover_stops_typing() {
    use futures::StreamExt;
    let log = std::env::var("DESKDIVE_LIVE_LOG").unwrap();
    let typed = || std::fs::metadata(&log).unwrap().len();
    let desktop = WaylandDesktop::with_settings(&crate::config::ControlSettings {
        wayland_input: true,
        wayland_monitor: true,
        ..Default::default()
    })
    .unwrap();
    let mut events = desktop.events();
    assert!(desktop.capabilities().input_injection, "no evdev access");
    let text = "The quick brown fox jumps over it ".repeat(20_000);
    for round in 1..=3 {
        println!("{round}/3: hands off for a moment.");
        while tokio::time::timeout(Duration::from_secs(1), events.next())
            .await
            .is_ok()
        {}
        let frame = desktop.observe(Default::default()).await.unwrap();
        let before = typed();
        let token = CancellationToken::new();
        let mut typing = std::pin::pin!(desktop.apply_paced(
            frame.observation_id,
            Primitive::Text(text.clone()),
            crate::control::ActionPacing::Fast,
            token.clone(),
        ));
        println!("{round}/3: typing. Press or hold a key now, for example Shift.");
        let event = tokio::select! {
            result = &mut typing => panic!("typing ended without a takeover: {result:?}"),
            event = events.next() => event.unwrap().unwrap(),
        };
        token.cancel();
        assert!(typing.await.is_err());
        desktop.release_all_inputs().await.unwrap();
        let mut now: libc::timespec = unsafe { std::mem::zeroed() };
        // SAFETY: the pointer addresses one writable timespec.
        assert_eq!(
            unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut now) },
            0
        );
        let now = now.tv_sec as u32 * 1000 + now.tv_nsec as u32 / 1_000_000;
        let took = now.wrapping_sub(event.server_time_ms.unwrap());
        assert!(desktop.held_inputs().unwrap().clear());
        // The window may still be reading what was sent before.
        tokio::time::sleep(Duration::from_millis(300)).await;
        let stopped = typed();
        tokio::time::sleep(Duration::from_secs(1)).await;
        println!(
            "{round}/3: stopped after {took} ms, {} characters typed",
            stopped - before
        );
        assert!(stopped > before, "nothing was typed");
        assert_eq!(typed(), stopped, "typing went on");
        assert!(took <= 100);
    }
}
