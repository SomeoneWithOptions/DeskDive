use std::time::Duration;

use deskdive::{
    audio::{AudioBackend, MockAudio},
    desktop::*,
    overlay::*,
    ui_copy::*,
};
use futures::{FutureExt, StreamExt, poll};
use tokio::time::{Instant, timeout};
use tokio_util::sync::CancellationToken;

#[cfg(all(target_os = "linux", feature = "wayland"))]
#[path = "fixtures/hyprland.rs"]
mod hyprland;
#[cfg(target_os = "linux")]
#[path = "fixtures/xvfb.rs"]
mod xvfb;

const LEFT: Rect = Rect {
    x: -150,
    y: -25,
    width: 150,
    height: 100,
};
const RIGHT: Rect = Rect {
    x: 0,
    y: 0,
    width: 200,
    height: 150,
};
const START: NormPoint = NormPoint { x: 0.0, y: 0.0 };
const END: NormPoint = NormPoint { x: 1.0, y: 1.0 };

fn displays() -> Vec<MonitorInfo> {
    vec![
        MonitorInfo {
            id: "left".into(),
            bounds: LEFT,
            scale_factor: 1.25,
            primary: false,
            work_area: None,
        },
        MonitorInfo {
            id: "right".into(),
            bounds: RIGHT,
            scale_factor: 2.0,
            primary: true,
            work_area: None,
        },
    ]
}

#[test]
fn mixed_dpi_offsets_round_trip_every_pixel() {
    let map = CoordinateMapper::new(displays()).unwrap();
    assert_eq!(
        map.bounds(None).unwrap(),
        Rect {
            x: -150,
            y: -25,
            width: 350,
            height: 175
        }
    );
    assert_eq!(map.to_physical(Some("left"), END).unwrap(), (-1, 74));
    assert_eq!(map.to_physical(Some("right"), END).unwrap(), (199, 149));
    assert_eq!(map.to_physical(None, START).unwrap(), (-150, -25));
    for monitor in displays() {
        let b = monitor.bounds;
        for y in b.y..b.y + b.height as i32 {
            for x in b.x..b.x + b.width as i32 {
                let point = map.to_normalized(None, x, y).unwrap();
                let logical = map.to_logical(None, point).unwrap();
                assert_eq!(logical.monitor_id, monitor.id);
                assert_eq!(logical.x, f64::from(x - b.x) / monitor.scale_factor);
                assert_eq!(logical.y, f64::from(y - b.y) / monitor.scale_factor);
                let normalized = map.from_logical(None, &logical).unwrap();
                assert_eq!(map.to_physical(None, normalized).unwrap(), (x, y));
            }
        }
    }
    assert!(map.to_logical(None, NormPoint { x: 0.1, y: 1.0 }).is_err());
    assert!(map.to_physical(Some("missing"), END).is_err());
    assert!(
        map.to_physical(
            None,
            NormPoint {
                x: f64::NAN,
                y: 0.2
            }
        )
        .is_err()
    );
    assert!(map.to_normalized(Some("left"), 0, 1).is_err());
}

async fn apply(
    d: &dyn DesktopBackend,
    id: u64,
    primitive: Primitive,
) -> Result<Receipt, DesktopError> {
    d.apply(id, primitive, CancellationToken::new()).await
}

#[tokio::test]
async fn cropped_observation_keeps_original_bounds_and_expires_on_dpi_change() {
    let d = FakeDesktop::with_monitors(displays()).unwrap();
    let mut frame = image::RgbaImage::new(350, 175);
    frame.put_pixel(150, 25, image::Rgba([40, 80, 120, 255]));
    d.set_frame(frame).unwrap();
    let mut req = CaptureRequest {
        monitor_id: Some("right".into()),
        max_size: None,
    };
    let full = d.observe(req.clone()).await.unwrap();
    assert_eq!(full.frame.get_pixel(0, 0).0, [40, 80, 120, 255]);
    assert!(full.pointer.is_none());
    req.max_size = Some((40, 40));
    let scaled = d.observe(req.clone()).await.unwrap();
    assert_eq!(scaled.frame.dimensions(), (40, 30));
    assert_eq!(scaled.bounds, RIGHT);
    let id = scaled.observation_id;
    apply(&d, id, Primitive::Move { point: END }).await.unwrap();
    let obs = d.observe(Default::default()).await.unwrap();
    assert_eq!(
        obs.pointer.unwrap().point.to_pixel(obs.bounds).unwrap(),
        (199, 149)
    );
    let mut changed = displays();
    changed[0].scale_factor = 1.5;
    d.set_monitors(changed).unwrap();
    assert!(
        matches!(apply(&d,id,Primitive::Move {point:START}).await,Err(DesktopError::StaleObservation(n)) if n == id)
    );
    req.max_size = Some((0, 32));
    assert!(matches!(
        d.observe(req).await,
        Err(DesktopError::InvalidInput(_))
    ));
}

#[tokio::test]
async fn observation_ring_is_bounded_and_rejects_evicted_actions() {
    let d = FakeDesktop::with_monitors(displays()).unwrap();
    let first = d.observe(Default::default()).await.unwrap();
    for _ in 0..32 {
        d.observe(Default::default()).await.unwrap();
    }
    let ring = d.observations();
    assert_eq!(ring.len(), 16);
    assert!(
        ring.windows(2)
            .all(|pair| pair[0].observation_id + 1 == pair[1].observation_id
                && pair[0].captured_at <= pair[1].captured_at)
    );
    assert!(matches!(
        apply(
            &d,
            first.observation_id,
            Primitive::Press {
                button: MouseButton::Left
            }
        )
        .await,
        Err(DesktopError::StaleObservation(_))
    ));
    assert!(d.recorded().is_empty());
}

fn drag() -> Primitive {
    Primitive::Drag {
        from: START,
        to: END,
        button: MouseButton::Left,
    }
}

#[tokio::test]
async fn click_and_scroll_in_a_virtual_desktop_gap_do_not_move_or_press() {
    let desktop = FakeDesktop::with_monitors(displays()).unwrap();
    let obs = desktop.observe(Default::default()).await.unwrap();
    let point = NormPoint::from_pixel(obs.bounds, -50, 120).unwrap();
    let mut events = desktop.events();
    for action in [
        Primitive::Click {
            point,
            button: MouseButton::Left,
            count: 1,
        },
        Primitive::Scroll {
            target: point,
            delta: 1,
        },
    ] {
        assert!(matches!(
            apply(&desktop, obs.observation_id, action).await,
            Err(DesktopError::InvalidInput(_))
        ));
    }
    assert!(futures::poll!(events.next()).is_pending());
    assert!(desktop.recorded().is_empty());
}

#[tokio::test(start_paused = true)]
async fn drag_has_ordered_intermediate_motion_and_a_receipt() {
    let d = FakeDesktop::with_monitors(displays()).unwrap();
    let obs = d.observe(Default::default()).await.unwrap();
    let mut events = d.events();
    let receipt = apply(&d, obs.observation_id, drag()).await.unwrap();
    assert!(receipt.started_at < receipt.completed_at);
    assert_eq!(receipt.observation_id, obs.observation_id);
    assert_eq!(d.recorded(), [drag()]);
    assert!(d.held_buttons().is_empty());
    let mut down = false;
    let mut path = vec![];
    loop {
        let event = events.next().await.unwrap().unwrap();
        assert_eq!(event.source, InputSource::Synthetic);
        match event.kind {
            InputKind::Button { pressed: true, .. } => down = true,
            InputKind::Motion { dx, dy } if down => path.push((dx, dy)),
            InputKind::Button { pressed: false, .. } => break,
            _ => {}
        }
    }
    assert!(path.len() > 1 && path.iter().all(|&(dx, dy)| dx > 0.0 && dy > 0.0));
    assert_eq!(path.iter().map(|p| p.0).sum::<f64>(), 349.0);
    assert_eq!(path.iter().map(|p| p.1).sum::<f64>(), 174.0);
}

#[tokio::test]
async fn cancellation_drop_and_failure_release_all_inputs() {
    let d = FakeDesktop::with_monitors(displays()).unwrap();
    let id = d.observe(Default::default()).await.unwrap().observation_id;
    let token = CancellationToken::new();
    let mut pending = d.apply(id, drag(), token.clone());
    assert!(poll!(&mut pending).is_pending());
    assert_eq!(d.held_buttons(), [MouseButton::Left]);
    token.cancel();
    assert!(matches!(pending.await, Err(DesktopError::Cancelled)));
    assert!(d.held_buttons().is_empty());
    let mut chord = d.apply(
        id,
        Primitive::Key {
            chord: vec!["Ctrl".into(), "a".into()],
        },
        CancellationToken::new(),
    );
    assert!(poll!(&mut chord).is_pending());
    assert_eq!(d.held_keys(), ["Ctrl"]);
    drop(chord);
    assert!(d.held_keys().is_empty());
    assert!(d.recorded().is_empty());
    apply(
        &d,
        id,
        Primitive::Press {
            button: MouseButton::Right,
        },
    )
    .await
    .unwrap();
    assert!(
        apply(
            &d,
            id,
            Primitive::Drag {
                from: START,
                to: NormPoint { x: 1.2, y: 0.5 },
                button: MouseButton::Left
            }
        )
        .await
        .is_err()
    );
    assert!(d.held_buttons().is_empty());
    let mut drag = d.apply(id, drag(), CancellationToken::new());
    assert!(poll!(&mut drag).is_pending());
    d.release_all_inputs().await.unwrap();
    assert!(d.held_buttons().is_empty());
    assert!(matches!(drag.await, Err(DesktopError::Cancelled)));
}

#[tokio::test]
async fn physical_and_synthetic_injection_do_not_share_held_state() {
    let d = FakeDesktop::new();
    let mut stream = d.events();
    let kind = InputKind::Button {
        button: MouseButton::Right,
        pressed: true,
        on_overlay: false,
    };
    d.inject_physical(kind.clone());
    d.inject_synthetic(kind.clone());
    for expected in [InputSource::Physical, InputSource::Synthetic] {
        let event = stream.next().await.unwrap().unwrap();
        assert_eq!(event.source, expected);
        assert_eq!(event.kind, kind);
    }
    assert!(d.held_buttons().is_empty());
}

#[tokio::test]
async fn pointer_reports_scroll_once_per_sample() {
    let d = FakeDesktop::with_monitors(displays()).unwrap();
    let id = d.observe(Default::default()).await.unwrap().observation_id;
    apply(
        &d,
        id,
        Primitive::Scroll {
            target: END,
            delta: -3,
        },
    )
    .await
    .unwrap();
    d.inject_physical(InputKind::Scroll { delta: 1 });
    let sample = d
        .observe(Default::default())
        .await
        .unwrap()
        .pointer
        .unwrap();
    assert_eq!(sample.point, END);
    assert_eq!(sample.scroll, -2);
    assert_eq!(
        d.observe(Default::default())
            .await
            .unwrap()
            .pointer
            .unwrap()
            .scroll,
        0
    );
}

#[tokio::test]
async fn mock_audio_flush_preserves_microphone_frames() {
    let audio = MockAudio::new();
    let mut input = audio.capture_16k();
    audio.push_capture(vec![i16::MIN, 7, i16::MAX]).unwrap();
    audio.play_24k(vec![11; 480]).await.unwrap();
    assert!(audio.is_playing());
    audio.flush_playback().await.unwrap();
    assert!(!audio.is_playing());
    assert!(audio.playback().is_empty());
    assert_eq!(
        input.next().await.unwrap().unwrap(),
        [i16::MIN, 7, i16::MAX]
    );
}

const WORKSPACE: Rect = Rect {
    x: 0,
    y: 0,
    width: 960,
    height: 540,
};

fn scene(pill: PillState) -> Scene {
    let at = |x, y| NormPoint::from_pixel(WORKSPACE, x, y).unwrap();
    Scene {
        revision: 9,
        bounds: WORKSPACE,
        pill,
        shapes: vec![
            OverlayShape::Circle {
                center: at(160, 210),
                radius_px: 42.0,
            },
            OverlayShape::Box {
                bounds: Rect {
                    x: 320,
                    y: 140,
                    width: 180,
                    height: 96,
                },
            },
            OverlayShape::Arrow {
                from: at(200, 350),
                to: at(430, 350),
            },
            OverlayShape::Label {
                at: at(550, 170),
                text: STATUS_LISTENING.into(),
            },
        ],
    }
}

fn center(r: Rect) -> (i32, i32) {
    (r.x + (r.width / 2) as i32, r.y + (r.height / 2) as i32)
}

fn review(id: u64, deadline: Instant) -> PillState {
    PillState::Reviewing(ReviewPrompt {
        review_id: id,
        presentation_id: id + 100,
        details: ReviewDetails::from_summary(STATUS_REVIEWING),
        deadline,
    })
}

#[tokio::test(start_paused = true)]
async fn overlay_rasterizes_four_shapes_and_hides_nested_captures() {
    let overlay = FakeOverlay::new();
    let mut events = overlay.events();
    let mut s = scene(PillState::Running);
    overlay.present(s.clone()).await.unwrap();
    let frame = overlay.render().unwrap().unwrap();
    for (x, y) in [(202, 210), (400, 140), (300, 350), (555, 182)] {
        assert!(
            frame.canvas.pixel(x, y).unwrap().alpha() > 0,
            "missing pixels at ({x},{y})"
        );
    }
    assert_eq!(frame.canvas.pixel(160, 210).unwrap().alpha(), 0);
    assert_eq!(frame.pill.pixel(0, 0).unwrap().alpha(), 0);
    let orb = frame.pill.pixel(21, frame.pill.height() / 2 - 3).unwrap();
    assert_eq!(
        [orb.red(), orb.green(), orb.blue(), orb.alpha()],
        [217, 78, 40, 255]
    );
    let outline = frame.canvas.pixel(300, 350).unwrap();
    assert_eq!(
        [outline.red(), outline.green(), outline.blue()],
        [244, 241, 234]
    );
    assert!(frame.layout.confirm.is_none());
    let (x, y) = center(frame.layout.editor.unwrap());
    overlay.click(x, y);
    assert_eq!(
        events.next().await.unwrap().unwrap(),
        OverlayEvent::BeginEdit
    );
    overlay.hide_for_capture().await.unwrap();
    overlay.hide_for_capture().await.unwrap();
    overlay.click(x, y);
    s.revision += 1;
    s.pill = PillState::Paused;
    overlay.present(s.clone()).await.unwrap();
    overlay.restore_after_capture().await.unwrap();
    assert!(overlay.is_hidden() && overlay.render().unwrap().is_none());
    overlay.restore_after_capture().await.unwrap();
    assert!(!overlay.is_hidden());
    assert_eq!(overlay.scene(), Some(s.clone()));
    let (x, y) = center(PillLayout::new(&s, WORKSPACE).resume.unwrap());
    overlay.click(x, y);
    assert_eq!(
        events.next().await.unwrap().unwrap(),
        OverlayEvent::ResumeClicked {
            verified_origin: true,
        }
    );
    s.pill = review(23, Instant::now() + Duration::from_secs(5));
    overlay.present(s.clone()).await.unwrap();
    let layout = PillLayout::new(&s, WORKSPACE);
    let (x, y) = center(layout.confirm.unwrap());
    tokio::time::advance(Duration::from_millis(250)).await;
    overlay.press(layout.bounds.x + x, layout.bounds.y + y);
    assert!(events.next().now_or_never().is_none());
    overlay.release(layout.bounds.x + x, layout.bounds.y + y);
    assert!(matches!(
        events.next().await.unwrap().unwrap(),
        OverlayEvent::ConfirmClicked(ReviewActivation {
            review_id: 23,
            presentation_id: 123,
            verified_origin: true,
            ..
        })
    ));
    let noop = NoopOverlay::new();
    assert!(!noop.supports_confirmation());
    noop.present(s).await.unwrap();
    assert!(
        timeout(Duration::from_millis(5), noop.events().next())
            .await
            .is_err()
    );
}

#[tokio::test(start_paused = true)]
async fn fake_review_needs_a_settled_press_and_matching_release_on_the_same_card() {
    let hud = FakeOverlay::new();
    let mut events = hud.events();
    let deadline = Instant::now() + Duration::from_secs(10);
    let first = scene(review(3, deadline));
    hud.present(first.clone()).await.unwrap();
    let l = PillLayout::new(&first, WORKSPACE);
    let screen = |r: Rect| {
        let (x, y) = center(r);
        (x + l.bounds.x, y + l.bounds.y)
    };
    let (x, y) = screen(l.confirm.unwrap());
    let (cx, cy) = screen(l.cancel.unwrap());
    let (sx, sy) = screen(l.stop.unwrap());
    tokio::time::advance(Duration::from_millis(249)).await;
    hud.press(x, y);
    tokio::time::advance(Duration::from_millis(1)).await;
    hud.release(x, y);
    hud.press(x, y);
    hud.release(cx, cy);
    hud.release(x, y);
    let (lx, ly) = center(l.confirm.unwrap());
    hud.click(lx, ly);
    hud.press(x, y);
    hud.present(scene(review(4, deadline))).await.unwrap();
    tokio::time::advance(Duration::from_millis(250)).await;
    hud.release(x, y);
    hud.press(x, y);
    hud.focus_lost();
    hud.release(x, y);
    hud.press(x, y);
    assert!(events.next().now_or_never().is_none());
    tokio::time::advance(Duration::from_millis(30)).await;
    hud.release(x, y);
    assert_eq!(
        events.next().now_or_never().unwrap().unwrap().unwrap(),
        OverlayEvent::ConfirmClicked(ReviewActivation {
            review_id: 4,
            presentation_id: 104,
            verified_origin: true,
            released_at: Instant::now()
        })
    );
    hud.release(x, y);
    hud.press(cx, cy);
    assert_eq!(
        events.next().now_or_never().unwrap().unwrap().unwrap(),
        OverlayEvent::CancelClicked(4)
    );
    hud.press(sx, sy);
    assert_eq!(
        events.next().now_or_never().unwrap().unwrap().unwrap(),
        OverlayEvent::StopClicked
    );
}

#[test]
fn review_countdown_and_buttons_never_confirm_a_timeout() {
    let now = Instant::now();
    let deadline = now + Duration::from_millis(2001);
    let s = scene(review(23, deadline));
    let layout = PillLayout::new(&s, WORKSPACE);
    assert!(layout.editor.is_none() && layout.resume.is_none());
    assert_eq!(
        s.pill.countdown(now),
        Some(FMT_AUTO_CANCEL.replace("{}", "3"))
    );
    assert_eq!(
        s.pill.countdown(deadline),
        Some(FMT_AUTO_CANCEL.replace("{}", "0"))
    );
    let (x, y) = center(layout.cancel.unwrap());
    assert_eq!(
        layout.hit_test(&s.pill, x, y, now, InputSource::Synthetic),
        None
    );
    let hit = |rect: Rect, when| {
        let (x, y) = center(rect);
        layout.hit_test(&s.pill, x, y, when, InputSource::Physical)
    };
    assert_eq!(
        hit(layout.confirm.unwrap(), now + Duration::from_millis(350)),
        Some(OverlayEvent::ConfirmClicked(ReviewActivation {
            review_id: 23,
            presentation_id: 123,
            released_at: now + Duration::from_millis(350),
            verified_origin: true
        }))
    );
    assert_eq!(
        hit(layout.cancel.unwrap(), now),
        Some(OverlayEvent::CancelClicked(23))
    );
    assert_eq!(
        hit(layout.confirm.unwrap(), deadline),
        Some(OverlayEvent::CancelClicked(23))
    );
    assert_eq!(
        hit(layout.stop.unwrap(), deadline),
        Some(OverlayEvent::StopClicked)
    );
    assert_eq!(
        layout.hit_test(&s.pill, -1, 30, now, InputSource::Physical),
        None
    );
}

#[cfg(target_os = "linux")]
fn audio_tool(dir: &tempfile::TempDir, name: &str, script: &str) -> std::path::PathBuf {
    use std::{fs, os::unix::fs::symlink, path::Path};
    let path = dir.path().join(name);
    fs::write(path.with_extension("sh"), script).unwrap();
    symlink(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("src/audio/test_tool.sh"),
        &path,
    )
    .unwrap();
    path
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn alsa_utils_stream_via_null_devices() {
    use deskdive::audio::LinuxAudio;
    if ["arecord", "aplay"].iter().any(|name| {
        std::process::Command::new(name)
            .arg("--version")
            .output()
            .is_err()
    }) {
        eprintln!("Skipping ALSA null-device smoke because arecord or aplay is missing.");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let recorder = audio_tool(
        &dir,
        "recorder",
        r#"exec arecord -D null --samples=640 "$@""#,
    );
    let player = audio_tool(&dir, "player", r#"exec aplay -D null "$@""#);
    let audio = LinuxAudio::with_programs(recorder, player);
    timeout(Duration::from_secs(3), async {
        let mut capture = audio.capture_16k();
        for _ in 0..2 {
            assert_eq!(capture.next().await.unwrap().unwrap().len(), 320);
        }
        assert!(capture.next().await.is_none());
        audio.play_24k(vec![0; 480]).await.unwrap();
        while audio.is_playing() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        audio.flush_playback().await.unwrap();
    })
    .await
    .unwrap();
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn linux_pcm_frames_and_flush_interrupt_a_live_subprocess() {
    use deskdive::audio::LinuxAudio;
    use std::{fs, path::Path};
    let dir = tempfile::tempdir().unwrap();
    let recorder = audio_tool(
        &dir,
        "record",
        r#"head -c 640 /dev/zero
printf '\001\200\377\177'"#,
    );
    let player = audio_tool(&dir, "play", "echo $$ > child\nexec sleep 10");
    let audio = LinuxAudio::with_programs(recorder, player);
    let mut capture = audio.capture_16k();
    assert_eq!(capture.next().await.unwrap().unwrap(), vec![0; 320]);
    assert_eq!(
        capture.next().await.unwrap().unwrap(),
        [i16::MIN + 1, i16::MAX]
    );
    assert!(capture.next().await.is_none());
    audio.play_24k(vec![1; 240_000]).await.unwrap();
    audio.play_24k(vec![2; 480]).await.unwrap();
    let child = dir.path().join("child");
    let pid = timeout(Duration::from_secs(2), async {
        loop {
            if let Some(id) = fs::read_to_string(&child)
                .ok()
                .and_then(|s| s.trim().parse::<u32>().ok())
            {
                break id;
            }
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
    })
    .await
    .unwrap();
    assert!(audio.is_playing());
    timeout(Duration::from_secs(1), audio.flush_playback())
        .await
        .unwrap()
        .unwrap();
    assert!(!audio.is_playing());
    assert!(!Path::new(&format!("/proc/{pid}")).exists());
}

#[cfg(all(target_os = "linux", feature = "wayland"))]
mod wayland_tests {
    use super::*;
    use std::{fs, os::unix::fs::PermissionsExt, path::Path};

    // Isolate compositor detection and PATH from the host and other tests.
    fn run_session(desktop: &str, helpers: &[(&str, &str)]) {
        let dir = tempfile::tempdir().unwrap();
        for (name, script) in helpers {
            let path = dir.path().join(name);
            fs::write(&path, format!("#!/bin/sh\n{script}\n")).unwrap();
            fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
        }
        let mut child = std::process::Command::new(std::env::current_exe().unwrap());
        child
            .arg("--exact")
            .arg(std::thread::current().name().unwrap())
            .current_dir(dir.path())
            .env("DESKDIVE_WAYLAND_FIXTURE", desktop)
            .env("PATH", dir.path())
            .env("XDG_RUNTIME_DIR", dir.path())
            .env("XDG_CURRENT_DESKTOP", desktop)
            .env("WAYLAND_DISPLAY", "missing")
            .env("DBUS_SESSION_BUS_ADDRESS", "unix:path=/nonexistent")
            .env_remove("WAYLAND_SOCKET")
            .env_remove("HYPRLAND_INSTANCE_SIGNATURE")
            .env_remove("SWAYSOCK");
        if desktop == "Hyprland" {
            child.env("HYPRLAND_INSTANCE_SIGNATURE", "fixture");
        }
        assert!(child.status().unwrap().success());
    }

    fn assert_capture_only(d: &dyn DesktopBackend) {
        assert_eq!(
            d.capabilities(),
            Capabilities {
                capture: true,
                ..Default::default()
            }
        );
    }

    #[tokio::test]
    async fn gnome_and_kwin_fallback_defer_portal_until_capture() {
        let Ok(session) = std::env::var("DESKDIVE_WAYLAND_FIXTURE") else {
            for desktop in ["GNOME", "KDE"] {
                run_session(
                    desktop,
                    &[
                        ("gst-inspect-1.0", "echo portal >> calls; exit 1"),
                        ("spectacle", "echo spectacle >> calls; exit 1"),
                    ],
                );
            }
            return;
        };
        let d = desktop_for(deskdive::session::Session::Wayland).unwrap();
        assert_capture_only(&*d);
        assert!(d.capture_backend().is_some());
        assert!(d.list_windows().await.unwrap().is_none());
        assert!(!d.focus_window_by_id("unavailable").await.unwrap());
        assert!(
            apply(&*d, 1, Primitive::Move { point: START })
                .await
                .is_err()
        );
        d.release_all_inputs().await.unwrap();
        let invalid = CaptureRequest {
            max_size: Some((1, 0)),
            ..Default::default()
        };
        assert!(matches!(
            d.observe(invalid).await,
            Err(DesktopError::InvalidInput(_))
        ));
        assert!(!Path::new("calls").exists());
        let err = d.observe(CaptureRequest::default()).await.unwrap_err();
        assert!(matches!(err, DesktopError::Unavailable(_)), "{err}");
        let expected = if session == "GNOME" {
            "portal\n"
        } else {
            "portal\nspectacle\n"
        };
        assert_eq!(fs::read_to_string("calls").unwrap(), expected);
    }

    #[tokio::test]
    async fn hyprland_observes_native_pixels_and_focus_without_input() {
        if std::env::var_os("DESKDIVE_WAYLAND_FIXTURE").is_none() {
            return run_session(
                "Hyprland",
                &[(
                    "grim",
                    r#"test "$1" = -o || exit 1
if [ "$2" = small ] && [ "$3 $4" != '-s 0.75' ]; then exit 1; fi
exec /bin/cat "$2.png""#,
                )],
            );
        }
        let requests = super::hyprland::serve(&std::env::current_dir().unwrap(), "fixture");
        fs::write("monitors.json", r#"[
            {"id":3,"name":"right","width":12,"height":8,"x":3840,"y":0,"scale":1,"transform":1},
            {"id":1,"name":"left","width":12,"height":12,"x":-10,"y":-5,"scale":1.2,"transform":0,"focused":true},
            {"id":2,"name":"main","width":4608,"height":12,"x":0,"y":0,"scale":1.2,"transform":0},
            {"id":4,"name":"small","width":6,"height":12,"x":3860,"y":0,"scale":0.75,"transform":0}
        ]"#).unwrap();
        for (name, width, color) in [
            ("left", 12, 11),
            ("main", 4608, 22),
            ("right", 8, 33),
            ("small", 6, 44),
        ] {
            image::RgbaImage::from_pixel(width, 12, image::Rgba([color, 0, 0, 255]))
                .save(format!("{name}.png"))
                .unwrap();
        }
        fs::write("activewindow.json", r#"{"address":"0xabc","title":"Notes","class":"editor","at":[-8,-4],"size":[5,5],"monitor":1}"#).unwrap();
        let d = desktop_for(deskdive::session::Session::Wayland).unwrap();
        let obs = d.observe(CaptureRequest::default()).await.unwrap();
        assert_capture_only(&*d);
        assert_eq!(d.capture_backend(), Some("grim"));
        assert_eq!(
            obs.bounds,
            Rect {
                x: -12,
                y: -6,
                width: 4650,
                height: 18
            }
        );
        assert_eq!(obs.monitors[0].scale_factor, 1.2);
        assert!(
            obs.monitors
                .iter()
                .all(|m| !m.primary && m.work_area.is_none())
        );
        assert_eq!(
            obs.monitors[2].bounds,
            Rect {
                x: 4608,
                y: 0,
                width: 8,
                height: 12
            }
        );
        assert_eq!(obs.frame[(0, 0)][0], 11);
        assert_eq!(obs.frame[(12 + 4607, 6)][0], 22);
        assert_eq!(obs.frame[(12 + 4608, 6)][0], 33);
        assert_eq!(obs.frame[(12 + 4631, 6)][0], 0);
        assert_eq!(obs.frame[(12 + 4632, 6)][0], 44);
        assert_eq!(obs.frame[(12, 0)][0], 0);
        assert_eq!(
            obs.active_window,
            Some(WindowInfo {
                id: "0xabc".into(),
                title: "Notes".into(),
                app: Some("editor".into()),
                bounds: Some(Rect {
                    x: -10,
                    y: -5,
                    width: 6,
                    height: 6
                }),
                editable: None,
            })
        );
        assert!(obs.pointer.is_none());
        assert!(
            apply(&*d, obs.observation_id, Primitive::Move { point: START })
                .await
                .is_err()
        );
        assert!(!d.focus_window_by_id("0xabc").await.unwrap());

        fs::write("activewindow.json", r#"{"address":"0xdef","title":"Mail"}"#).unwrap();
        // Versions without process and stable IDs still give metadata, but
        // cannot prove that the same window keeps focus.
        assert_eq!(
            d.window_identity(&obs).unwrap(),
            WindowIdentity::from(obs.active_window.as_ref().unwrap())
        );
        let passive = d.observe_passive(CaptureRequest::default()).await.unwrap();
        assert_eq!(passive.observation_id, 0);
        let focus = passive.active_window.unwrap();
        assert_eq!(focus.id, "0xdef");
        assert_eq!(
            (focus.app, focus.editable, focus.bounds),
            (None, None, None)
        );
        for unknown in [
            "{}",
            r#"{"title":"Notes"}"#,
            r#"{"address":"0x0","title":"invalid"}"#,
            "invalid",
        ] {
            fs::write("activewindow.json", unknown).unwrap();
            let frame = d
                .observe(CaptureRequest {
                    monitor_id: Some("left".into()),
                    max_size: None,
                })
                .await
                .unwrap();
            assert!(frame.active_window.is_none() && frame.pointer.is_none());
        }
        assert!(
            requests
                .lock()
                .unwrap()
                .iter()
                .all(|r| r == "j/monitors" || r == "j/activewindow")
        );
        // Missing native scale must not turn into 1x or reuse the stale layout.
        fs::write(
            "monitors.json",
            r#"[{"name":"left","width":12,"height":12,"x":-10,"y":-5,"transform":0}]"#,
        )
        .unwrap();
        assert!(matches!(
            d.observe(CaptureRequest::default()).await,
            Err(DesktopError::Unavailable(_))
        ));
    }

    #[tokio::test]
    async fn hyprland_preflight_follows_the_observed_window_without_input() {
        use deskdive::desktop::{ObservationRef, SurfaceEvidence};
        if std::env::var_os("DESKDIVE_WAYLAND_FIXTURE").is_none() {
            return run_session("Hyprland", &[("grim", r#"exec /bin/cat "$2.png""#)]);
        }
        let requests = super::hyprland::serve(&std::env::current_dir().unwrap(), "fixture");
        image::RgbaImage::from_pixel(120, 120, image::Rgba([9, 0, 0, 255]))
            .save("left.png")
            .unwrap();
        let window = |stable: &str, x: i32| {
            format!(
                r#"{{"address":"0xabc","title":"Notes","class":"editor","pid":7,"stableId":"{stable}",
                "mapped":true,"hidden":false,"visible":true,"acceptsInput":true,"at":[{x},-40],"size":[50,50],
                "workspace":{{"id":1,"name":"1"}},"floating":false,"pinned":false,"fullscreen":0}}"#
            )
        };
        let show = |window: String| {
            fs::write("clients.json", format!("[{window}]")).unwrap();
            fs::write("activewindow.json", window).unwrap();
        };
        fs::write("monitors.json", r#"[{"name":"left","width":120,"height":120,"x":-100,"y":-50,"scale":1.2,
            "transform":0,"activeWorkspace":{"id":1,"name":"1"},"specialWorkspace":{"id":0,"name":""},"reserved":[0,0,0,0]}]"#).unwrap();
        fs::write("layers.json", r#"{"left":{"levels":{"2":[],"3":[]}}}"#).unwrap();
        fs::write("locked.json", r#"{"locked":false}"#).unwrap();
        let settings = [
            ("resize_on_border", r#"{"bool":false}"#),
            ("border_size", r#"{"int":2}"#),
            ("extend_border_grab_area", r#"{"int":15}"#),
        ];
        for (name, value) in settings {
            fs::write(format!("getoption general:{name}.json"), value).unwrap();
        }
        show(window("a1", -80));
        let d = desktop_for(deskdive::session::Session::Wayland).unwrap();
        let obs = d.observe(CaptureRequest::default()).await.unwrap();
        let foreground = d.window_identity(&obs).unwrap();
        assert_eq!(
            (foreground.process_id, foreground.lifetime.as_deref()),
            (Some(7), Some("a1"))
        );
        let anchor = (-80, -30);
        let hit = d.hit_window(anchor, &foreground);
        assert_eq!(hit.as_ref(), Some(&foreground));
        assert_eq!(d.hit_window((-3, 40), &foreground), None);
        let binding = d.binding().reference;
        let mut target = TargetBinding {
            observation: ObservationRef {
                surface_id: binding.surface_id,
                observation_id: obs.observation_id.try_into().unwrap(),
            },
            evidence: SurfaceEvidence {
                binding,
                topology_revision: 1,
                layout_revision: 1,
                source_revision: 0,
                foreground: Some(foreground),
                geometry: d.window_geometry(obs.observation_id),
                hit,
            },
            anchor: Some(anchor),
        };
        // The real 5 ms limit applies here, so allow for a stalled test thread.
        let check = async |target: &TargetBinding| {
            for _ in 0..20 {
                match d.preflight(target).await {
                    CheckResult::Unavailable => {}
                    result => return result,
                }
            }
            CheckResult::Unavailable
        };
        for anchor in [Some(anchor), None] {
            target.anchor = anchor;
            target.evidence.hit = target.evidence.hit.filter(|_| anchor.is_some());
            show(window("a1", -80));
            assert_eq!(check(&target).await, CheckResult::Matched);
            show(window("b2", -80));
            assert_eq!(check(&target).await, CheckResult::Changed);
            show(window("a1", -79));
            assert_eq!(check(&target).await, CheckResult::Changed);
        }
        show(window("a1", -80));
        fs::write("locked.json", r#"{"locked":true}"#).unwrap();
        assert_eq!(check(&target).await, CheckResult::Unavailable);
        assert_capture_only(&*d);
        assert!(
            requests
                .lock()
                .unwrap()
                .iter()
                .flat_map(|r| r.trim_start_matches("[[BATCH]]").split(';'))
                .all(|c| {
                    let c = c.trim_start_matches("j/");
                    c.starts_with("getoption ")
                        || ["locked", "activewindow", "clients", "layers", "monitors"].contains(&c)
                })
        );
    }

    #[tokio::test]
    async fn live_wayland_read_only_smoke() {
        if !deskdive::session::wayland_reachable() {
            eprintln!("Skipping Wayland smoke: no compositor answers on WAYLAND_DISPLAY.");
            return;
        }
        let tool = deskdive::desktop::wayland::CaptureTool::detect();
        let mut commands: Vec<&str> = tool.command().into_iter().collect();
        if tool == deskdive::desktop::wayland::CaptureTool::KWin {
            // The test binary is not named deskdive, so KWin ScreenShot2
            // refuses it and the backend falls back to spectacle.
            commands.push("spectacle");
        }
        for command in commands {
            if std::process::Command::new(command)
                .arg("-h")
                .output()
                .is_err()
            {
                eprintln!("Skipping Wayland smoke: `{command}` is not installed.");
                return;
            }
        }
        let d = desktop_for(deskdive::session::Session::Wayland).unwrap();
        let o = d
            .observe(CaptureRequest {
                monitor_id: None,
                max_size: Some((480, 270)),
            })
            .await
            .unwrap();
        let caps = d.capabilities();
        assert!(caps.capture && !o.monitors.is_empty());
        assert!(o.frame.width() <= 480 && o.frame.height() <= 270);
        // Input is not implemented yet. This pins that honesty: nothing may
        // claim a capability the backend cannot deliver.
        assert!(!caps.input_injection && !caps.physical_input_monitoring);
        eprintln!("Wayland {caps:?}, {} monitor(s)", o.monitors.len());
    }
}

#[cfg(target_os = "linux")]
mod x11_tests {
    use super::*;
    use deskdive::desktop::x11::XInputSources;
    use x11rb::{
        connection::Connection,
        protocol::{
            Event,
            shape::{ConnectionExt as _, SK},
            xinput::{DeviceType, XIDeviceInfo},
            xproto::{
                AtomEnum, ConnectionExt as _, CreateWindowAux, EventMask, InputFocus, KeyButMask,
                MapState, PropMode, Window, WindowClass,
            },
        },
        rust_connection::RustConnection,
        wrapper::ConnectionExt as _,
    };

    #[test]
    fn xi2_classification_uses_slave_sourceid_and_refreshes_on_hotplug() {
        let device = |id, type_, name: &str| XIDeviceInfo {
            deviceid: id,
            type_,
            attachment: 2,
            enabled: true,
            name: name.as_bytes().to_vec(),
            classes: vec![],
        };
        let mut devices = vec![
            device(2, DeviceType::MASTER_POINTER, "Virtual core pointer"),
            device(15, DeviceType::SLAVE_POINTER, "Virtual core XTEST pointer"),
            device(
                27,
                DeviceType::SLAVE_KEYBOARD,
                "Virtual core XTEST keyboard",
            ),
            device(21, DeviceType::SLAVE_POINTER, "USB mouse"),
            device(
                32,
                DeviceType::MASTER_KEYBOARD,
                "Virtual core XTEST keyboard",
            ),
        ];
        let ids = XInputSources::from_devices(&devices);
        for source in [2, 4, 5, 21, 32, 255] {
            assert_eq!(ids.classify(source), InputSource::Physical);
        }
        assert!(ids.physical_pointer(21));
        for source in [2, 15, 27, 32, 255] {
            assert!(!ids.physical_pointer(source));
        }
        for source in [15, 27] {
            assert_eq!(ids.classify(source), InputSource::Synthetic);
        }
        devices[1].name = b"USB mouse".to_vec();
        assert_eq!(
            XInputSources::from_devices(&devices).classify(15),
            InputSource::Physical
        );
    }

    #[tokio::test]
    async fn live_display_read_only_smoke() {
        // Reachable, not merely set: XWayland exports DISPLAY, and a stale one
        // outlives its server. Wayland desktops are covered by their own test.
        if !deskdive::session::x11_reachable() {
            eprintln!("Skipping X11 display smoke: no X server answers on DISPLAY.");
            return;
        }
        let d = desktop_for(deskdive::session::Session::X11).unwrap();
        let o = d
            .observe(CaptureRequest {
                monitor_id: None,
                max_size: Some((480, 270)),
            })
            .await
            .unwrap();
        assert!(d.capabilities().capture && !o.monitors.is_empty());
        assert!(o.frame.width() <= 480 && o.frame.height() <= 270);
        assert!(o.frame.pixels().all(|px| px[3] == 255));
        eprintln!(
            "X11 {:?}, {} monitor(s)",
            d.capabilities(),
            o.monitors.len()
        );
    }

    // Never actuate on the user's active display, even when DISPLAY is set.
    #[test]
    fn isolated_xvfb() {
        const CHILD: &str = "DESKDIVE_XVFB_TEST_CHILD";
        if let Ok(mode) = std::env::var(CHILD) {
            tokio::runtime::Runtime::new()
                .unwrap()
                .block_on(isolated_session(mode == "shm"));
            return;
        }
        for (mode, flag) in [("shm", "+extension"), ("fallback", "-extension")] {
            let (_display_lock, mut xvfb) = super::xvfb::command("152").unwrap();
            let result = xvfb
                .args(["-s", &format!("-screen 0 960x540x24 {flag} MIT-SHM")])
                .arg(std::env::current_exe().unwrap())
                .args(["--exact", "x11_tests::isolated_xvfb", "--nocapture"])
                .env("XDG_SESSION_TYPE", "x11")
                .env(CHILD, mode)
                .env("DESKDIVE_X11_REPEAT_KEY_GAP_MS", "18")
                .output();
            if matches!(&result,Err(e) if e.kind()==std::io::ErrorKind::NotFound) {
                eprintln!("Skipping isolated X11 interaction because xvfb-run is unavailable.");
                return;
            }
            let output = result.unwrap();
            assert!(
                output.status.success(),
                "{mode}\n{}\n{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            eprintln!("Isolated Xvfb {mode} passed");
        }
    }

    async fn isolated_session(shm: bool) {
        use x11rb::protocol::xinput::{ConnectionExt as _, Device};
        let (conn, screen) = x11rb::connect(None).unwrap();
        let root = conn.setup().roots[screen].root;
        conn.xinput_xi_query_version(2, 1).unwrap().reply().unwrap();
        let devices = conn
            .xinput_xi_query_device(Device::ALL)
            .unwrap()
            .reply()
            .unwrap();
        assert!(devices.infos.iter().any(|d| d.name == b"Xvfb mouse"));
        let d = X11Desktop::new().unwrap();
        let mut events = d.events();
        let target = test_window(&conn, root);
        let obs = d.observe(Default::default()).await.unwrap();
        assert_eq!(obs.active_window.as_ref().unwrap().title, STATUS_READY);
        assert_eq!(d.uses_shm(), shm);
        assert_eq!(obs.frame.dimensions(), (960, 540));
        assert!(d.capabilities().physical_input_monitoring && d.capabilities().input_injection);
        let id = obs.observation_id;
        apply(
            &d,
            id,
            Primitive::Click {
                point: END,
                button: MouseButton::Left,
                count: 2,
            },
        )
        .await
        .unwrap();
        let mut clicks = 0;
        while clicks < 2 {
            let event = timeout(Duration::from_secs(2), events.next())
                .await
                .unwrap()
                .unwrap()
                .unwrap();
            assert_eq!(event.source, InputSource::Synthetic, "{:?}", event.kind);
            if matches!(event.kind, InputKind::Button { pressed: true, .. }) {
                clicks += 1;
            }
        }
        let p = conn.query_pointer(root).unwrap().reply().unwrap();
        assert_eq!((p.root_x, p.root_y), (959, 539));
        let cancel = CancellationToken::new();
        let mut action = d.apply(id, drag(), cancel.clone());
        tokio::select! {
            result = &mut action => panic!("drag ended before press: {result:?}"),
            result = timeout(Duration::from_secs(2), async {
                while !matches!(events.next().await.unwrap().unwrap().kind, InputKind::Button { pressed: true, .. }) {}
            }) => result.unwrap(),
        }
        assert!(
            conn.query_pointer(root)
                .unwrap()
                .reply()
                .unwrap()
                .mask
                .contains(KeyButMask::BUTTON1)
        );
        cancel.cancel();
        assert!(matches!(action.await, Err(DesktopError::Cancelled)));
        assert!(
            !conn
                .query_pointer(root)
                .unwrap()
                .reply()
                .unwrap()
                .mask
                .contains(KeyButMask::BUTTON1)
        );
        let bad_chord = Primitive::Key {
            chord: vec!["Ctrl".into(), "no-such-keysym".into()],
        };
        assert!(matches!(
            apply(&d, id, bad_chord).await,
            Err(DesktopError::InvalidInput(_))
        ));
        assert!(
            !conn
                .query_pointer(root)
                .unwrap()
                .reply()
                .unwrap()
                .mask
                .contains(KeyButMask::CONTROL)
        );
        let mut raw = d.events();
        apply(
            &d,
            id,
            Primitive::Scroll {
                target: END,
                delta: -2,
            },
        )
        .await
        .unwrap();
        apply(
            &d,
            id,
            Primitive::Key {
                chord: vec!["Escape".into()],
            },
        )
        .await
        .unwrap();
        let mut scroll = 0;
        loop {
            let event = timeout(Duration::from_secs(2), raw.next())
                .await
                .unwrap()
                .unwrap()
                .unwrap();
            assert_eq!(event.source, InputSource::Synthetic);
            match event.kind {
                InputKind::Scroll { delta } => scroll += delta,
                InputKind::Key { key, pressed: true } if key == "Escape" => break,
                _ => {}
            }
        }
        assert_eq!(scroll, -2);
        conn.destroy_window(target).unwrap().check().unwrap();
        foreign_hud_blocks_root_capture(&conn, root, &d).await;
        isolated_hud(&conn, root, &d).await;
        split_displays(&conn, root, &d).await;
    }

    // This separate X connection owns no in-process HudRegistration.
    async fn foreign_hud_blocks_root_capture(conn: &RustConnection, root: Window, d: &X11Desktop) {
        for name in [
            b"_DESKDIVE_PILL".as_slice(),
            b"_DESKDIVE_CANVAS",
            b"_DESKDIVE_PANEL",
        ] {
            let window = test_window(conn, root);
            let atom = conn.intern_atom(false, name).unwrap().reply().unwrap().atom;
            conn.change_property32(PropMode::REPLACE, window, atom, AtomEnum::CARDINAL, &[1])
                .unwrap()
                .check()
                .unwrap();
            assert!(matches!(d.observe(Default::default()).await,
                Err(DesktopError::Unavailable(message)) if message == "Another DeskDive HUD is visible on X11"));
            conn.unmap_window(window).unwrap().check().unwrap();
            d.observe(Default::default()).await.unwrap();
            conn.destroy_window(window).unwrap().check().unwrap();
        }
    }

    async fn split_displays(conn: &RustConnection, root: Window, d: &X11Desktop) {
        use x11rb::protocol::randr::{self, ConnectionExt as _};
        let old = d.observe(Default::default()).await.unwrap();
        let outputs = conn
            .randr_get_screen_resources_current(root)
            .unwrap()
            .reply()
            .unwrap()
            .outputs;
        // Present two actual RandR monitors at approximately 96 and 192 DPI.
        for (name, x, width, mm, outputs) in [
            ("left", 0, 400, 106, vec![]),
            ("right", 400, 560, 74, outputs),
        ] {
            let atom = conn
                .intern_atom(false, name.as_bytes())
                .unwrap()
                .reply()
                .unwrap()
                .atom;
            let info = randr::MonitorInfo {
                name: atom,
                primary: x != 0,
                automatic: false,
                x,
                y: 0,
                width,
                height: 540,
                width_in_millimeters: mm,
                height_in_millimeters: if x == 0 { 143 } else { 71 },
                outputs,
            };
            conn.randr_set_monitor(root, info).unwrap().check().unwrap();
        }
        assert!(matches!(
            apply(d, old.observation_id, Primitive::Move { point: END }).await,
            Err(DesktopError::StaleObservation(_))
        ));
        let right = d
            .observe(CaptureRequest {
                monitor_id: Some("right".into()),
                max_size: Some((280, 300)),
            })
            .await
            .unwrap();
        assert_eq!(right.monitors.len(), 2);
        assert_eq!(right.frame.dimensions(), (280, 270));
        assert_eq!(
            right.bounds,
            Rect {
                x: 400,
                y: 0,
                width: 560,
                height: 540
            }
        );
        let by_id = |id: &str| right.monitors.iter().find(|m| m.id == id).unwrap();
        assert!((by_id("left").scale_factor - 1.0).abs() < 0.01);
        assert!((by_id("right").scale_factor - 2.0).abs() < 0.01);
        apply(d, right.observation_id, Primitive::Move { point: START })
            .await
            .unwrap();
        let p = conn.query_pointer(root).unwrap().reply().unwrap();
        assert_eq!((p.root_x, p.root_y), (400, 0));
        apply(d, right.observation_id, Primitive::Move { point: END })
            .await
            .unwrap();
        let p = conn.query_pointer(root).unwrap().reply().unwrap();
        assert_eq!((p.root_x, p.root_y), (959, 539));
    }

    fn test_window(conn: &RustConnection, root: Window) -> Window {
        let window = conn.generate_id().unwrap();
        let attrs = CreateWindowAux::new()
            .override_redirect(1)
            .background_pixel(0x204161)
            .event_mask(EventMask::BUTTON_PRESS | EventMask::KEY_PRESS);
        conn.create_window(
            0,
            window,
            root,
            0,
            0,
            960,
            540,
            0,
            WindowClass::INPUT_OUTPUT,
            0,
            &attrs,
        )
        .unwrap()
        .check()
        .unwrap();
        conn.change_property8(
            PropMode::REPLACE,
            window,
            AtomEnum::WM_NAME,
            AtomEnum::STRING,
            STATUS_READY.as_bytes(),
        )
        .unwrap()
        .check()
        .unwrap();
        conn.map_window(window).unwrap().check().unwrap();
        conn.set_input_focus(InputFocus::PARENT, window, x11rb::CURRENT_TIME)
            .unwrap()
            .check()
            .unwrap();
        window
    }

    fn inspect_surfaces(conn: &RustConnection, root: Window) -> (Window, Window) {
        let atom = |name: &[u8]| conn.intern_atom(true, name).unwrap().reply().unwrap().atom;
        let windows = conn.query_tree(root).unwrap().reply().unwrap().children;
        let property = |id: Window, name: u32| {
            conn.get_property(false, id, name, AtomEnum::ANY, 0, 12)
                .unwrap()
                .reply()
                .unwrap()
        };
        let find = |name: &[u8]| {
            let tag = atom(name);
            *windows
                .iter()
                .find(|&&id| {
                    property(id, tag)
                        .value32()
                        .is_some_and(|mut v| v.next() == Some(1))
                })
                .unwrap()
        };
        let canvas = find(b"_DESKDIVE_CANVAS");
        let pill = find(b"_DESKDIVE_PILL");
        assert_ne!(canvas, pill);
        for w in [canvas, pill] {
            let attrs = conn.get_window_attributes(w).unwrap().reply().unwrap();
            assert!(attrs.override_redirect);
            assert_eq!(attrs.map_state, MapState::VIEWABLE);
            assert_eq!(conn.get_geometry(w).unwrap().reply().unwrap().depth, 32);
            let hints = property(w, AtomEnum::WM_HINTS.into());
            assert_eq!(hints.value32().unwrap().nth(1), Some(0));
            assert!(property(w, atom(b"WM_PROTOCOLS")).value.is_empty());
            let states = property(w, atom(b"_NET_WM_STATE"));
            assert!(
                states
                    .value32()
                    .unwrap()
                    .any(|v| v == atom(b"_NET_WM_STATE_ABOVE"))
            );
        }
        assert!(
            conn.shape_get_rectangles(canvas, SK::INPUT)
                .unwrap()
                .reply()
                .unwrap()
                .rectangles
                .is_empty()
        );
        let geom = conn.get_geometry(canvas).unwrap().reply().unwrap();
        assert_eq!((geom.width, geom.height), (960, 540));
        let geom = conn.get_geometry(pill).unwrap().reply().unwrap();
        assert!(geom.width < 960 && geom.height < 100);
        (canvas, pill)
    }

    async fn click(d: &X11Desktop, id: u64, x: i32, y: i32) {
        apply(
            d,
            id,
            Primitive::Click {
                point: NormPoint::from_pixel(WORKSPACE, x, y).unwrap(),
                button: MouseButton::Left,
                count: 1,
            },
        )
        .await
        .unwrap();
    }

    // Metacity rebuilds _NET_WM_STATE on MapNotify, even for override-redirect
    // windows. Reproduce the rewrite without requiring a particular WM in CI.
    async fn wm_state_rewrite(conn: &RustConnection, window: Window) {
        let atom = |name: &[u8]| conn.intern_atom(false, name).unwrap().reply().unwrap().atom;
        let state = atom(b"_NET_WM_STATE");
        let sticky = atom(b"_NET_WM_STATE_STICKY");
        let above = atom(b"_NET_WM_STATE_ABOVE");
        conn.change_property32(PropMode::REPLACE, window, state, AtomEnum::ATOM, &[sticky])
            .unwrap()
            .check()
            .unwrap();
        timeout(Duration::from_secs(1), async {
            loop {
                let properties = conn
                    .get_property(false, window, state, AtomEnum::ATOM, 0, 32)
                    .unwrap()
                    .reply()
                    .unwrap();
                let atoms = properties.value32().unwrap().collect::<Vec<_>>();
                if atoms.contains(&above) && atoms.contains(&sticky) {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("restore ABOVE while retaining the WM's atoms");
    }

    async fn new_client_below_hud(
        conn: &RustConnection,
        root: Window,
        canvas: Window,
        pill: Window,
    ) {
        let client = conn.generate_id().unwrap();
        conn.create_window(
            0,
            client,
            root,
            0,
            0,
            960,
            540,
            0,
            WindowClass::INPUT_OUTPUT,
            0,
            &CreateWindowAux::new(),
        )
        .unwrap()
        .check()
        .unwrap();
        conn.map_window(client).unwrap().check().unwrap();
        timeout(Duration::from_secs(1), async {
            loop {
                let order = conn.query_tree(root).unwrap().reply().unwrap().children;
                let index = |window| order.iter().position(|w| *w == window).unwrap();
                if index(client) < index(canvas) && index(canvas) < index(pill) {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("HUD covered by new application");
        conn.destroy_window(client).unwrap().check().unwrap();
    }

    async fn grouped_text(conn: &RustConnection, pill: Window, d: &X11Desktop, id: u64) -> String {
        use x11rb::{
            connection::RequestConnection,
            protocol::{
                xkb::{self, ConnectionExt as _, Group, ID},
                xproto::{ChangeWindowAttributesAux, ModMask},
            },
        };
        // Exercise both layout orders in the two isolated Xvfb sessions.
        let layout = if d.uses_shm() { "us,ru" } else { "ru,us" };
        let result = std::process::Command::new("setxkbmap")
            .args(["-layout", layout])
            .status();
        if matches!(&result, Err(e) if e.kind() == std::io::ErrorKind::NotFound) {
            eprintln!("Skipping grouped keyboard test because setxkbmap is unavailable.");
            return String::new();
        }
        assert!(result.unwrap().success());
        assert!(
            conn.xkb_use_extension(1, 0)
                .unwrap()
                .reply()
                .unwrap()
                .supported
        );
        conn.change_window_attributes(
            pill,
            &ChangeWindowAttributesAux::new().event_mask(EventMask::KEY_PRESS),
        )
        .unwrap()
        .check()
        .unwrap();
        let kbd = ID::USE_CORE_KBD.into();
        let sample = "Ёёё Привет Русский ЙЩЪЫ Aa";
        for (active, caps) in [(Group::M1, ModMask::default()), (Group::M2, ModMask::LOCK)] {
            conn.send_trait_request_without_reply(xkb::LatchLockStateRequest {
                device_spec: kbd,
                affect_mod_locks: ModMask::LOCK,
                mod_locks: caps,
                lock_group: true,
                group_lock: active,
                ..Default::default()
            })
            .unwrap()
            .check()
            .unwrap();
            let started = Instant::now();
            apply(d, id, Primitive::Text(sample.into())).await.unwrap();
            // Ёёё, сс and Aa all use adjacent identical physical codes.
            assert!(started.elapsed() >= Duration::from_millis(4 * 25));
            let state = conn.xkb_get_state(kbd).unwrap().reply().unwrap();
            assert_eq!(state.group, active);
            assert_eq!(state.locked_group, active);
            assert_eq!(state.latched_group, 0);
            assert_eq!(state.locked_mods & ModMask::LOCK, caps);

            // Check native keys independently of the Pill's own decoder. In
            // the Xvfb evdev map 49 is grave/ё, 38 is a/ф and 50 is Shift_L.
            let keys: Vec<_> = std::iter::from_fn(|| conn.poll_for_event().unwrap())
                .filter_map(|event| match event {
                    Event::KeyPress(e) if e.event == pill && e.detail != 50 => {
                        Some((e.detail, (u16::from(e.state) >> 13) & 3))
                    }
                    _ => None,
                })
                .collect();
            let ru = u16::from(layout.starts_with("us"));
            assert_eq!(keys.len(), sample.chars().count());
            assert_eq!(&keys[..3], &[(49, ru); 3], "{layout} {active:?}");
            assert_eq!(&keys[keys.len() - 2..], &[(38, 1 - ru); 2]);
        }
        sample.repeat(2)
    }

    async fn isolated_hud(conn: &RustConnection, root: Window, d: &X11Desktop) {
        let cm = conn
            .intern_atom(false, b"_NET_WM_CM_S0")
            .unwrap()
            .reply()
            .unwrap()
            .atom;
        let composited =
            conn.get_selection_owner(cm).unwrap().reply().unwrap().owner != x11rb::NONE;
        let painted = || async {
            if composited {
                tokio::time::sleep(Duration::from_millis(150)).await;
            }
        };
        let target = test_window(conn, root);
        painted().await;
        let focus = || conn.get_input_focus().unwrap().reply().unwrap().focus;
        let before = d.observe(Default::default()).await.unwrap();
        assert_eq!(before.active_window.unwrap().title, STATUS_READY);
        assert_eq!(before.frame.get_pixel(202, 210).0, [32, 65, 97, 255]);
        let id = before.observation_id;
        let overlay = X11Overlay::new().unwrap();
        let mut events = overlay.events();
        // The owner starts without an observation, and discards it on pause or stop.
        let empty = Rect {
            x: 0,
            y: 0,
            width: 1,
            height: 1,
        };
        let mut initial = scene(PillState::Ready);
        initial.bounds = empty;
        initial.shapes.clear();
        overlay.present(initial.clone()).await.unwrap();
        let (canvas, pill) = inspect_surfaces(conn, root);
        let assert_centered = |state: &PillState| {
            let g = conn.get_geometry(pill).unwrap().reply().unwrap();
            let width = conn.get_geometry(root).unwrap().reply().unwrap().width;
            assert_eq!(
                (g.x, g.y),
                (((width - g.width) / 2) as i16, 18),
                "{state:?}"
            );
        };
        assert_centered(&initial.pill);
        for (state, bounds) in [
            (PillState::Running, WORKSPACE),
            (
                review(40, Instant::now() + Duration::from_secs(5)),
                WORKSPACE,
            ),
            (PillState::Paused, empty),
            (PillState::Terminated, empty),
        ] {
            initial.pill = state;
            initial.bounds = bounds;
            overlay.present(initial.clone()).await.unwrap();
            assert_centered(&initial.pill);
        }
        let mut s = scene(PillState::Running);
        overlay.present(s.clone()).await.unwrap();
        painted().await;
        assert_centered(&s.pill);
        if !composited {
            new_client_below_hud(conn, root, canvas, pill).await;
        }
        wm_state_rewrite(conn, canvas).await;
        wm_state_rewrite(conn, pill).await;
        let on_screen = |id| {
            conn.get_window_attributes(id)
                .unwrap()
                .reply()
                .unwrap()
                .map_state
                == MapState::VIEWABLE
        };
        assert_eq!(focus(), target);
        // A real XTest click on an opaque annotation must reach the client.
        click(d, id, 202, 210).await;
        assert_eq!(
            conn.query_pointer(root).unwrap().reply().unwrap().child,
            target
        );
        let delivered: Vec<_> = std::iter::from_fn(|| conn.poll_for_event().unwrap()).collect();
        assert!(delivered.iter().any(|event| {
            matches!(event, Event::ButtonPress(e) if e.event == target && (e.event_x,e.event_y) == (202,210))
        }), "{delivered:?}");
        let visible = d.observe(Default::default()).await.unwrap();
        assert_ne!(
            visible.frame.get_pixel(202, 210),
            before.frame.get_pixel(202, 210)
        );
        let layout = PillLayout::new(&s, WORKSPACE);
        let (x, y) = center(layout.bounds);
        assert_ne!(
            visible.frame.get_pixel(x as u32, y as u32),
            before.frame.get_pixel(x as u32, y as u32)
        );
        overlay.hide_for_capture().await.unwrap();
        let pill_accepts_input = || {
            !conn
                .shape_get_rectangles(pill, SK::INPUT)
                .unwrap()
                .reply()
                .unwrap()
                .rectangles
                .is_empty()
        };
        assert!(!on_screen(canvas) && !on_screen(pill));
        assert!(!pill_accepts_input());
        let clean = d.observe(Default::default()).await.unwrap();
        assert!(clean.frame == before.frame, "capture included HUD pixels");
        overlay.restore_after_capture().await.unwrap();
        assert!(on_screen(canvas) && on_screen(pill));
        assert!(pill_accepts_input());
        assert_centered(&s.pill);
        painted().await;
        let restored = d.observe(Default::default()).await.unwrap();
        assert!(restored.frame == visible.frame, "remapping lost pixels");
        let check = |layout: &PillLayout, region: Rect| {
            let (x, y) = center(region);
            click(d, id, layout.bounds.x + x, layout.bounds.y + y)
        };
        let mut raw = d.events();
        check(&layout, layout.editor.unwrap()).await;
        assert_eq!(next_overlay(&mut events).await, OverlayEvent::BeginEdit);
        assert_eq!(focus(), target, "must wait until Editing");
        loop {
            let input = timeout(Duration::from_secs(2), raw.next())
                .await
                .unwrap()
                .unwrap()
                .unwrap();
            assert_eq!(input.source, InputSource::Synthetic);
            if let InputKind::Button {
                pressed: true,
                on_overlay,
                ..
            } = input.kind
            {
                assert!(on_overlay);
                break;
            }
        }
        s.pill = PillState::Editing;
        overlay.present(s.clone()).await.unwrap();
        assert_eq!(focus(), pill);
        // Editing moves keyboard focus from the test client to the pill.
        let editor_id = d.observe(Default::default()).await.unwrap().observation_id;
        X11Desktop::set_repeat_key_gap_ms(25);
        let prefix = grouped_text(conn, pill, d, editor_id).await;
        let map = || {
            conn.get_keyboard_mapping(8, 248)
                .unwrap()
                .reply()
                .unwrap()
                .keysyms
        };
        let initial_map = map();
        let started = Instant::now();
        let message = "hello bookkeeper Ab界界面操作测试😀字Ω";
        apply(d, editor_id, Primitive::Text(format!("{message}!")))
            .await
            .unwrap();
        // ll, oo, kk, ee and the temporary Unicode keycode for 界.
        assert!(started.elapsed() >= Duration::from_millis(5 * 25));
        for key in ["Backspace", "Enter"] {
            apply(
                d,
                editor_id,
                Primitive::Key {
                    chord: vec![key.into()],
                },
            )
            .await
            .unwrap();
        }
        assert_eq!(
            next_overlay(&mut events).await,
            OverlayEvent::SubmitCommand(format!("{prefix}{message}"))
        );
        assert_eq!(focus(), target);
        assert!(
            map() == initial_map,
            "temporary Unicode mapping not restored"
        );
        for cancelled in [true, false] {
            let token = CancellationToken::new();
            let mut text = d.apply(id, Primitive::Text("中断".into()), token.clone());
            assert!(poll!(&mut text).is_pending());
            assert!(map() != initial_map);
            if cancelled {
                token.cancel();
                assert!(matches!(text.await, Err(DesktopError::Cancelled)));
            } else {
                drop(text);
            }
            assert!(map() == initial_map, "aborted Unicode mapping not restored");
        }
        s.pill = PillState::Paused;
        overlay.present(s.clone()).await.unwrap();
        let paused = PillLayout::new(&s, WORKSPACE);
        check(&paused, paused.resume.unwrap()).await;
        assert_eq!(
            next_overlay(&mut events).await,
            OverlayEvent::ResumeClicked {
                verified_origin: false,
            }
        );
        assert_eq!(focus(), target);
        // XTest cannot dismiss or activate a review.
        s.pill = review(41, Instant::now() + Duration::from_secs(4));
        overlay.present(s.clone()).await.unwrap();
        let controls = PillLayout::new(&s, WORKSPACE);
        check(&controls, controls.cancel.unwrap()).await;
        check(&controls, controls.confirm.unwrap()).await;
        assert!(
            timeout(Duration::from_millis(100), events.next())
                .await
                .is_err()
        );
        assert_eq!(focus(), target);
        s.pill = review(43, Instant::now() + Duration::from_millis(40));
        overlay.present(s.clone()).await.unwrap();
        assert_eq!(
            next_overlay(&mut events).await,
            OverlayEvent::CancelClicked(43)
        );
        let controls = PillLayout::new(&s, WORKSPACE);
        check(&controls, controls.stop.unwrap()).await;
        assert_eq!(next_overlay(&mut events).await, OverlayEvent::StopClicked);
        assert_eq!(focus(), target);
    }

    async fn next_overlay(
        events: &mut futures::stream::BoxStream<'static, Result<OverlayEvent, OverlayError>>,
    ) -> OverlayEvent {
        timeout(Duration::from_secs(2), events.next())
            .await
            .unwrap()
            .unwrap()
            .unwrap()
    }
}
