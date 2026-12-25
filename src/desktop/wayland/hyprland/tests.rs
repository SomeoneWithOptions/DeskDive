use super::*;
use crate::desktop::ObservationRef;
use CheckResult::{Changed, Matched, Unavailable};
use serde_json::{Value, json};
use std::os::unix::net::UnixListener;

/// Captured from Hyprland 0.57.2 at 1.5x, with titles and hardware names
/// removed. Four tiled windows share one rectangle on four workspaces.
const REPLY: &str = include_str!("../../../../tests/fixtures/hyprland-0.57.2.txt");
const EDITOR: &str = "0x5579215bd1d0";
const VAULT: &str = "0x55792150eb50";
/// Screenshot pixel and its place in the notification layer's column.
const CENTER: (i32, i32) = (1500, 1000);
const RIGHT: (i32, i32) = (3600, 1000);

#[derive(Clone)]
struct Desk {
    locked: Value,
    active: Value,
    clients: Value,
    layers: Value,
    monitors: Value,
    settings: [Value; 3],
}

impl Desk {
    fn real() -> Self {
        let mut values = serde_json::Deserializer::from_str(REPLY).into_iter();
        let mut next = || values.next().unwrap().unwrap();
        Self {
            locked: next(),
            active: next(),
            clients: next(),
            layers: next(),
            monitors: next(),
            settings: std::array::from_fn(|_| next()),
        }
    }

    fn reply(&self) -> Vec<u8> {
        [
            &self.locked,
            &self.active,
            &self.clients,
            &self.layers,
            &self.monitors,
            &self.settings[0],
            &self.settings[1],
            &self.settings[2],
        ]
        .map(Value::to_string)
        .join("\n\n\n")
        .into_bytes()
    }

    fn client(&mut self, address: &str) -> &mut Value {
        self.clients
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|c| c["address"] == address)
            .unwrap()
    }

    /// Change the focused window in both replies, as Hyprland would.
    fn focused(&mut self, change: impl Fn(&mut Value)) {
        change(&mut self.active);
        change(self.client(EDITOR));
    }

    /// A copy of the editor on the workspace that is shown.
    fn add(&mut self, address: &str, at: [i32; 2], size: [i32; 2], floating: bool) -> &mut Value {
        let mut window = self.active.clone();
        window["address"] = json!(address);
        window["stableId"] = json!(address);
        window["at"] = json!(at);
        window["size"] = json!(size);
        window["floating"] = json!(floating);
        let clients = self.clients.as_array_mut().unwrap();
        clients.push(window);
        clients.last_mut().unwrap()
    }

    fn layer(&mut self, level: &str, namespace: &str, pid: u32, area: [i32; 4]) {
        let [x, y, w, h] = area;
        self.layers["DP-2"]["levels"][level]
            .as_array_mut()
            .unwrap()
            .push(json!({"x": x, "y": y, "w": w, "h": h, "namespace": namespace, "pid": pid}));
    }

    fn without_notifications(mut self) -> Self {
        self.layers["DP-2"]["levels"]["3"] = json!([]);
        self
    }

    fn layout(&self) -> Vec<WaylandMonitor> {
        let monitors: Vec<Monitor> = serde_json::from_value(self.monitors.clone()).unwrap();
        place_monitors(outputs(&monitors).unwrap()).unwrap()
    }
}

/// Name, logical position and size, native size, scale.
pub type Output = (&'static str, (i32, i32), (u32, u32), (u32, u32), f64);

pub fn layout(outputs: &[Output]) -> Vec<WaylandMonitor> {
    let output = |&(name, (x, y), (width, height), native, scale): &Output| LogicalOutput {
        name: name.into(),
        logical: Rect {
            x,
            y,
            width,
            height,
        },
        native,
        scale,
    };
    place_monitors(outputs.iter().map(output).collect()).unwrap()
}

type Case<'a> = (&'a str, &'a dyn Fn(&mut Desk));

struct Server {
    hyprland: Hyprland,
    path: PathBuf,
    _dir: tempfile::TempDir,
}

/// Answer each connection with the next reply, then repeat the last one.
fn serve(replies: Vec<Vec<u8>>, passthrough: &[&str]) -> Server {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("s");
    let listener = UnixListener::bind(&path).unwrap();
    std::thread::spawn(move || {
        let mut replies = replies.into_iter().peekable();
        let mut last = Vec::new();
        while let Ok((mut stream, _)) = listener.accept() {
            let mut request = [0; 256];
            let size = stream.read(&mut request).unwrap_or(0);
            assert_eq!(&request[..size], SNAPSHOT.as_bytes());
            last = replies.next().unwrap_or(last);
            let _ = stream.write_all(&last);
        }
    });
    let passthrough: Vec<_> = passthrough.iter().map(|s| (*s).to_owned()).collect();
    let mut hyprland = Hyprland::new(path.clone(), &passthrough);
    // These tests are about answers. A stalled test thread is not one.
    hyprland.check_limit = Duration::from_secs(10);
    Server {
        hyprland,
        path,
        _dir: dir,
    }
}

fn meta(layout: &[WaylandMonitor]) -> ObservationMeta {
    let bounds = monitor_union(layout).unwrap();
    ObservationMeta {
        observation_id: 1,
        captured_at: tokio::time::Instant::now(),
        bounds,
        frame_size: (bounds.width, bounds.height),
        monitor_id: None,
        monitors: layout.iter().map(|m| m.info.clone()).collect(),
    }
}

fn binding() -> crate::surface::SurfaceBinding {
    DesktopBackend::binding(&crate::desktop::FakeDesktop::new())
}

/// The pin that an observation of `desk` and an unambiguous hit would produce.
fn pin(desk: &Desk, anchor: Option<(i32, i32)>) -> TargetBinding {
    let active: ActiveWindow = serde_json::from_value(desk.active.clone()).unwrap();
    let (window, foreground) = active.describe(&desk.layout()).unwrap();
    let binding = binding().reference;
    TargetBinding {
        observation: ObservationRef {
            surface_id: binding.surface_id,
            observation_id: 1.try_into().unwrap(),
        },
        evidence: SurfaceEvidence {
            binding,
            topology_revision: 3,
            layout_revision: 4,
            source_revision: 0,
            geometry: window.bounds.map(|outer_bounds| WindowGeometry {
                outer_bounds,
                visible_frame_bounds: None,
            }),
            hit: anchor.map(|_| foreground.clone()),
            foreground: Some(foreground),
        },
        anchor,
    }
}

/// Pin `before`, then check it against `after`.
fn check_with(
    before: &Desk,
    after: &Desk,
    anchor: Option<(i32, i32)>,
    passthrough: &[&str],
) -> CheckResult {
    let server = serve(vec![after.reply()], passthrough);
    let layout = before.layout();
    server.hyprland.observed(&layout);
    server
        .hyprland
        .check(&pin(before, anchor), &meta(&layout), binding())
        .unwrap_or(Unavailable)
}

fn check(after: &Desk, anchor: Option<(i32, i32)>) -> CheckResult {
    check_with(&Desk::real(), after, anchor, &["omarchy-notifications"])
}

fn hit(desk: &Desk, point: (i32, i32), passthrough: &[&str]) -> Option<String> {
    let server = serve(vec![desk.reply()], passthrough);
    server.hyprland.observed(&desk.layout());
    server.hyprland.window_at(point).map(|w| w.id)
}

#[test]
fn a_real_desktop_matches_only_the_window_on_the_shown_workspace() {
    let desk = Desk::real();
    // Three more windows report `visible` at the same place on other workspaces.
    assert_eq!(hit(&desk, CENTER, &[]).as_deref(), Some(EDITOR));
    assert_eq!(check(&desk, Some(CENTER)), Matched);
    assert_eq!(check(&desk, None), Matched);
    // The bar and the gap around the window belong to no window.
    assert_eq!(check(&desk, Some((1500, 20))), Unavailable);
    assert_eq!(check(&desk, Some((5, 1000))), Changed);
}

#[test]
fn a_permanent_layer_blocks_its_area_until_it_is_configured() {
    let desk = Desk::real();
    let set = ["omarchy-notifications"];
    assert_eq!(hit(&desk, RIGHT, &[]), None);
    assert_eq!(hit(&desk, RIGHT, &["omarchy"]), None);
    assert_eq!(hit(&desk, RIGHT, &set).as_deref(), Some(EDITOR));
    for (anchor, passthrough, expected) in [
        (Some(RIGHT), &[][..], Unavailable),
        (Some(CENTER), &[], Matched),
        (Some(RIGHT), &set, Matched),
        // Any unknown layer above the windows could hold the keyboard.
        (None, &[], Unavailable),
        (None, &set, Matched),
    ] {
        assert_eq!(
            check_with(&desk, &desk, anchor, passthrough),
            expected,
            "{anchor:?} {passthrough:?}"
        );
    }
}

#[test]
fn a_launcher_or_lock_screen_takes_the_keyboard_from_the_reported_window() {
    let mut desk = Desk::real();
    desk.layer("2", "launcher", 9, [900, 400, 600, 400]);
    assert_eq!(check(&desk, None), Unavailable);
    assert_eq!(check(&desk, Some(CENTER)), Unavailable);
    assert_eq!(check(&desk, Some((300, 1000))), Matched);
    let mut desk = Desk::real();
    desk.locked = json!({"locked": true});
    for anchor in [None, Some(CENTER)] {
        assert_eq!(check(&desk, anchor), Unavailable);
    }
    assert_eq!(hit(&desk, CENTER, &[]), None);
}

#[test]
fn only_our_click_through_canvas_may_cover_a_target() {
    let me = std::process::id();
    let full = [0, 0, 2560, 1440];
    for (namespace, pid, click) in [
        ("deskdive-canvas", me, Matched),
        ("deskdive-canvas", me + 1, Unavailable),
        ("deskdive-pill", me, Unavailable),
        ("deskdive-panel", me, Unavailable),
    ] {
        let mut desk = Desk::real();
        desk.layer("3", namespace, pid, full);
        assert_eq!(check(&desk, Some(CENTER)), click, "{namespace} {pid}");
        // None of our own layers asks for the keyboard.
        let typed = if pid == me { Matched } else { Unavailable };
        assert_eq!(check(&desk, None), typed, "{namespace} {pid}");
    }
}

#[test]
fn stacking_is_never_guessed() {
    let base = Desk::real().without_notifications();
    let over = |change: &dyn Fn(&mut Desk)| {
        let mut desk = base.clone();
        change(&mut desk);
        hit(&desk, CENTER, &[])
    };
    let area = ([800, 500], [600, 400]);
    let one = Some("0xa1".to_owned());
    assert_eq!(
        over(&|d| {
            d.add("0xa1", area.0, area.1, true);
        }),
        one,
        "floating over tiled"
    );
    assert_eq!(
        over(&|d| {
            let window = d.add("0xa1", area.0, area.1, true);
            window["pinned"] = json!(true);
            window["workspace"] = json!({"address": "9", "id": 9, "name": "9"});
        }),
        one,
        "pinned from another workspace"
    );
    let unclear: [Case; 6] = [
        ("two floating", &|d| {
            d.add("0xa1", area.0, area.1, true);
            d.add("0xa2", area.0, area.1, true);
        }),
        ("two tiled", &|d| {
            d.add("0xa1", area.0, area.1, false);
        }),
        ("fullscreen with a floating window", &|d| {
            d.client(EDITOR)["fullscreen"] = json!(2);
            d.add("0xa1", area.0, area.1, true);
        }),
        ("maximized elsewhere", &|d| {
            d.add("0xa1", [0, 100], [100, 100], false)["fullscreen"] = json!(1);
        }),
        ("transparent", &|d| {
            d.add("0xa1", area.0, area.1, true)["visible"] = json!(false);
        }),
        // (1500, 1000) is unit 1000.3, and positions are truncated.
        ("within a unit of a floating edge", &|d| {
            d.add("0xa1", [1001, 500], [600, 400], true);
        }),
    ];
    for (name, change) in unclear {
        assert_eq!(over(change), None, "{name}");
    }
    let editor = Some(EDITOR.to_owned());
    let ignored: [Case; 4] = [
        ("fullscreen alone", &|d| {
            d.client(EDITOR)["fullscreen"] = json!(2);
        }),
        ("hidden", &|d| {
            d.add("0xa1", area.0, area.1, true)["hidden"] = json!(true);
        }),
        ("inactive group member", &|d| {
            d.add("0xa1", area.0, area.1, false)["acceptsInput"] = json!(false);
        }),
        ("floating on a hidden workspace", &|d| {
            d.client(VAULT)["floating"] = json!(true);
        }),
    ];
    for (name, change) in ignored {
        assert_eq!(over(change), editor, "{name}");
    }
}

#[test]
fn a_floating_border_that_resizes_is_not_a_click_on_the_window_behind() {
    let mut desk = Desk::real().without_notifications();
    // (1500, 1000) is about unit (1000, 667), 6 units left of this window.
    desk.add("0xa1", [1006, 500], [600, 400], true);
    let editor = Some(EDITOR.to_owned());
    assert_eq!(hit(&desk, CENTER, &[]), None);
    desk.settings[2]["int"] = json!(3);
    assert_eq!(hit(&desk, CENTER, &[]), editor, "narrow border");
    desk.settings[1]["int"] = json!(4);
    assert_eq!(
        hit(&desk, CENTER, &[]),
        None,
        "border and extra area add up"
    );
    desk.settings[0]["bool"] = json!(false);
    assert_eq!(hit(&desk, CENTER, &[]), editor, "resizing disabled");
    desk.settings[0] = json!({"int": 1});
    assert_eq!(hit(&desk, CENTER, &[]), None, "older switch");
    desk.settings[0] = json!({});
    assert_eq!(hit(&desk, (300, 1000), &[]), None, "unknown");
}

#[test]
fn an_open_special_workspace_covers_the_one_below() {
    let special = json!({"address": "special:magic", "name": "special:magic"});
    let mut desk = Desk::real().without_notifications();
    desk.add("0xa1", [600, 300], [1300, 800], false)["workspace"] = special.clone();
    assert_eq!(hit(&desk, CENTER, &[]).as_deref(), Some(EDITOR), "closed");
    desk.monitors[0]["specialWorkspace"] = special;
    assert_eq!(hit(&desk, CENTER, &[]).as_deref(), Some("0xa1"), "open");
    assert_eq!(hit(&desk, (300, 1000), &[]), None, "beside it");
}

#[test]
fn a_replaced_moved_closed_or_unfocused_window_is_changed() {
    let changes: [Case; 7] = [
        ("same address, new window", &|d| {
            d.focused(|w| w["stableId"] = json!("18000099"));
        }),
        ("same address, new process", &|d| {
            d.focused(|w| w["pid"] = json!(77));
        }),
        ("moved", &|d| d.focused(|w| w["at"] = json!([12, 42]))),
        ("resized", &|d| {
            d.focused(|w| w["size"] = json!([2540, 1300]))
        }),
        ("closed", &|d| {
            d.active = json!({});
            d.clients
                .as_array_mut()
                .unwrap()
                .retain(|c| c["address"] != EDITOR);
        }),
        ("focus moved", &|d| d.active = d.client(VAULT).clone()),
        ("monitor changed", &|d| {
            d.monitors[0]["scale"] = json!(2.0);
        }),
    ];
    for (name, change) in changes {
        let mut desk = Desk::real();
        change(&mut desk);
        for anchor in [None, Some(CENTER)] {
            assert_eq!(check(&desk, anchor), Changed, "{name} {anchor:?}");
        }
    }
    let mut desk = Desk::real();
    desk.add("0xa1", [800, 500], [600, 400], true);
    assert_eq!(check(&desk, Some(CENTER)), Changed, "popup in front");
    assert_eq!(check(&desk, None), Matched);
}

#[test]
fn a_reused_address_without_a_lifetime_is_refused() {
    let mut desk = Desk::real();
    // This process exists, so its start time can stand in.
    desk.focused(|w| {
        w.as_object_mut().unwrap().remove("stableId");
        w["pid"] = json!(std::process::id());
    });
    assert_eq!(
        check_with(&desk, &desk, None, &["omarchy-notifications"]),
        Matched
    );
    for pid in [-1, 0, i64::from(i32::MAX)] {
        desk.focused(|w| w["pid"] = json!(pid));
        for anchor in [None, Some(CENTER)] {
            let result = check_with(&desk, &desk, anchor, &["omarchy-notifications"]);
            assert_eq!(result, Unavailable, "{pid} {anchor:?}");
        }
        assert_eq!(hit(&desk, CENTER, &[]), None);
    }
}

#[test]
fn fractional_scale_and_negative_offsets_map_to_the_right_monitor() {
    let mut desk = Desk::real();
    let left = &mut desk.monitors[0];
    left["name"] = json!("eDP-1");
    left["width"] = json!(1920);
    left["height"] = json!(1200);
    left["scale"] = json!(1.2);
    left["x"] = json!(-1600);
    left["y"] = json!(-200);
    left["activeWorkspace"] = json!({"address": "2", "id": 2, "name": "2"});
    let left = left.clone();
    let main = Desk::real();
    desk.monitors = json!([left, main.monitors[0]]);
    desk.layers["eDP-1"] = json!({"levels": {"0": [], "1": [], "2": [], "3": []}});
    let vault = desk.client(VAULT);
    vault["at"] = json!([-1590, -158]);
    vault["size"] = json!([1580, 948]);
    let layout = desk.layout();
    let bounds = |name: &str| {
        let monitor = layout.iter().find(|m| m.info.id == name).unwrap();
        monitor.info.bounds
    };
    let (small, large) = (bounds("eDP-1"), bounds("DP-2"));
    assert!(small.x < 0 && small.y < 0);
    let at = |b: Rect, x: i32, y: i32| (b.x + x, b.y + y);
    for (point, expected) in [
        (at(small, 900, 600), Some(VAULT)),
        (at(small, 14, 52), Some(VAULT)),
        // The gap on the left of the window is 10 units, or 12 pixels.
        (at(small, 5, 600), None),
        (at(large, 1500, 1000), Some(EDITOR)),
        // Outside every monitor.
        ((small.x, large.y + 2000), None),
    ] {
        assert_eq!(hit(&desk, point, &[]).as_deref(), expected, "{point:?}");
    }
    let set = ["omarchy-notifications"];
    let anchor = Some(at(large, 1500, 1000));
    assert_eq!(check_with(&desk, &desk, anchor, &set), Matched);
    // A floating window across both monitors has no single mapping.
    desk.focused(|w| {
        w["at"] = json!([-100, 100]);
        w["floating"] = json!(true);
    });
    assert_eq!(check_with(&desk, &desk, anchor, &set), Unavailable);
    // A bar on one monitor does not vouch for the other.
    desk.layers.as_object_mut().unwrap().remove("eDP-1");
    assert_eq!(hit(&desk, at(large, 1500, 1000), &set), None);
}

#[test]
fn incomplete_or_malformed_replies_are_no_evidence() {
    let real = Desk::real();
    let layout = real.layout();
    let text = real.reply();
    let mut missing = real.clone();
    missing
        .client(VAULT)
        .as_object_mut()
        .unwrap()
        .remove("acceptsInput");
    let mut trailing = text.clone();
    trailing.extend_from_slice(b"\n\n\nunknown request");
    let mut oversized = text.clone();
    oversized.resize(MAX_REPLY + 1, b' ');
    for reply in [
        Vec::new(),
        b"unknown request".to_vec(),
        text[..text.len() / 2].to_vec(),
        missing.reply(),
        trailing,
        oversized,
    ] {
        let server = serve(vec![reply], &["omarchy-notifications"]);
        server.hyprland.observed(&layout);
        let target = pin(&real, Some(CENTER));
        assert_eq!(
            server.hyprland.check(&target, &meta(&layout), binding()),
            None
        );
        assert_eq!(server.hyprland.window_at(CENTER), None);
    }
}

#[test]
fn a_slow_full_or_missing_socket_is_refused_on_time() {
    let real = Desk::real();
    let layout = real.layout();
    let target = pin(&real, Some(CENTER));
    let refused = |hyprland: &Hyprland| {
        hyprland.observed(&layout);
        let start = Instant::now();
        assert_eq!(hyprland.check(&target, &meta(&layout), binding()), None);
        // Generous for a loaded test machine, but far from waiting it out.
        assert!(start.elapsed() < Duration::from_millis(250));
    };
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("s");
    let hyprland = Hyprland::new(path.clone(), &[]);
    refused(&hyprland);
    std::fs::write(&path, "not a socket").unwrap();
    refused(&hyprland);
    std::fs::remove_file(&path).unwrap();
    // Nobody accepts. The queue fills up, and connect must not block either.
    let _listener = UnixListener::bind(&path).unwrap();
    let mut queued = Vec::new();
    while let Ok(stream) = connect(&path, Some(Duration::from_millis(5))) {
        queued.push(stream);
        assert!(queued.len() < 100_000);
        if queued.len() == 1 {
            refused(&hyprland);
        }
    }
    refused(&hyprland);
}

#[test]
fn one_late_answer_stops_a_click_but_not_a_text() {
    let real = Desk::real();
    let layout = real.layout();
    for (anchor, late, expected) in [
        (Some(CENTER), 1, None),
        (None, 5, Some(Matched)),
        (None, TYPING_TRIES, None),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s");
        let listener = UnixListener::bind(&path).unwrap();
        let reply = real.reply();
        std::thread::spawn(move || {
            let mut unanswered = Vec::new();
            while let Ok((mut stream, _)) = listener.accept() {
                if unanswered.len() < late {
                    unanswered.push(stream);
                    continue;
                }
                let _ = stream.read(&mut [0; 256]);
                let _ = stream.write_all(&reply);
            }
        });
        let mut hyprland = Hyprland::new(path, &["omarchy-notifications".into()]);
        hyprland.check_limit = Duration::from_millis(50);
        hyprland.observed(&layout);
        let target = pin(&real, anchor);
        let result = hyprland.check(&target, &meta(&layout), binding());
        assert_eq!(result, expected, "{anchor:?} {late}");
    }
}

#[test]
fn another_layout_or_a_missing_pin_never_reaches_the_compositor() {
    let real = Desk::real();
    let layout = real.layout();
    let server = serve(vec![real.reply()], &["omarchy-notifications"]);
    std::fs::remove_file(&server.path).unwrap();
    let target = pin(&real, Some(CENTER));
    // No layout was observed yet.
    let result = server.hyprland.check(&target, &meta(&layout), binding());
    assert_eq!(result, Some(Changed));
    server.hyprland.observed(&layout);
    let mut unpinned = target;
    unpinned.evidence.foreground = None;
    let result = server.hyprland.check(&unpinned, &meta(&layout), binding());
    assert_eq!(result, None);
}

#[test]
fn a_contradicted_layout_is_dropped_until_the_next_observation() {
    let real = Desk::real();
    let layout = real.layout();
    let mut moved = real.clone();
    moved.monitors[0]["scale"] = json!(2.0);
    let server = serve(
        vec![real.reply(), moved.reply(), real.reply()],
        &["omarchy-notifications"],
    );
    let check = || {
        let target = pin(&real, Some(CENTER));
        server.hyprland.check(&target, &meta(&layout), binding())
    };
    server.hyprland.observed(&layout);
    assert_eq!(check(), Some(Matched));
    assert!(!server.hyprland.layout_lost());
    assert_eq!(check(), Some(Changed));
    assert!(server.hyprland.layout_lost());
    // The old layout coming back is not enough.
    assert_eq!(check(), Some(Changed));
    server.hyprland.observed(&layout);
    assert_eq!(check(), Some(Matched));
}

/// Read-only. Needs a live Hyprland session with a focused window.
#[tokio::test]
#[ignore]
async fn live_checks_stay_within_the_press_budget() {
    let settings = crate::config::ControlSettings {
        wayland_passthrough_layers: std::env::var("DESKDIVE_PASSTHROUGH")
            .map(|names| names.split(',').map(str::to_owned).collect())
            .unwrap_or_default(),
        ..Default::default()
    };
    let desktop = WaylandDesktop::with_settings(&settings).unwrap();
    let frame = desktop.observe(Default::default()).await.unwrap();
    let id = frame.observation_id;
    let foreground = desktop.window_identity(&frame).unwrap();
    assert!(proven(&foreground));
    let geometry = desktop.window_geometry(id).unwrap();
    let area = geometry.outer_bounds;
    let anchor = (
        area.x + area.width as i32 / 2,
        area.y + area.height as i32 / 2,
    );
    let hit = desktop.hit_window(anchor, &foreground);
    assert_eq!(hit.as_ref(), Some(&foreground));
    let binding = desktop.binding().reference;
    let mut target = TargetBinding {
        observation: ObservationRef {
            surface_id: binding.surface_id,
            observation_id: id.try_into().unwrap(),
        },
        evidence: SurfaceEvidence {
            binding,
            topology_revision: 1,
            layout_revision: 1,
            source_revision: 0,
            foreground: Some(foreground),
            geometry: Some(geometry),
            hit,
        },
        anchor: Some(anchor),
    };
    for anchor in [Some(anchor), None] {
        target.anchor = anchor;
        // A focus-only action has no hit to compare.
        target.evidence.hit = target.evidence.hit.filter(|_| anchor.is_some());
        let mut results = HashMap::new();
        let mut times = Vec::new();
        for _ in 0..200 {
            let start = Instant::now();
            let result = desktop.preflight(&target).await;
            times.push(start.elapsed());
            *results.entry(format!("{result:?}")).or_insert(0) += 1;
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        times.sort();
        let (median, p99, max) = (times[100], times[197], times[199]);
        eprintln!("anchor {anchor:?}: {results:?} median {median:?} p99 {p99:?} max {max:?}");
        assert!(p99 < Duration::from_millis(8));
        assert!(results.contains_key("Matched"));
    }
}
