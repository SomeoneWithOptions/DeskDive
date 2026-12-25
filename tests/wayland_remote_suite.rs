//! Native Wayland policy and portal protocol, without a host display or input devices.
#![cfg(target_os = "linux")]

use deskdive::config::ControlSettings;
use deskdive::control::ActionPacing;
use deskdive::desktop::{
    CaptureRequest, DesktopBackend, DesktopError, FakeDesktop, InputKind, MouseButton, NormPoint,
    Primitive,
};
use tokio_util::sync::CancellationToken;

#[cfg(feature = "wayland")]
#[path = "fixtures/wayland_remote/portal.rs"]
mod portal;

#[test]
fn wayland_control_requires_opt_in() {
    let defaults = ControlSettings::default();
    assert!(!defaults.wayland_input);
    assert!(!defaults.wayland_monitor);
    assert!(!defaults.wayland_restore_token);
}

#[tokio::test(start_paused = true)]
async fn calm_rechecks_physical_distance_after_hover() {
    use std::time::Duration;
    for (dx, dy, allowed) in [(2., 2., true), (3., 0., false), (0., -3., false)] {
        let desktop = FakeDesktop::new();
        let frame = desktop.observe(CaptureRequest::default()).await.unwrap();
        let click = desktop.apply_paced(
            frame.observation_id,
            Primitive::Click {
                point: NormPoint { x: 0., y: 0. },
                button: MouseButton::Left,
                count: 1,
            },
            ActionPacing::Calm,
            CancellationToken::new(),
        );
        let (result, ()) = tokio::join!(click, async {
            tokio::time::sleep(Duration::from_millis(100)).await;
            desktop.inject_physical(InputKind::Motion { dx, dy });
        });
        if allowed {
            result.unwrap();
        } else {
            assert!(matches!(result, Err(DesktopError::Cancelled)));
        }
        assert_eq!(desktop.recorded().len(), usize::from(allowed));
        assert!(desktop.held_buttons().is_empty());
    }
}

#[cfg(feature = "wayland")]
#[test]
fn stripped_environment_prefers_portal_only_with_session_bus() {
    use deskdive::desktop::wayland::CaptureTool;
    const CHILD: &str = "DESKDIVE_EXPECT_CAPTURE";
    if let Ok(expected) = std::env::var(CHILD) {
        assert_eq!(CaptureTool::detect().name(), expected);
        return;
    }
    for (env, expected) in [
        (None, CaptureTool::Portal),
        (Some(("XDG_CURRENT_DESKTOP", " ")), CaptureTool::Portal),
        (Some(("DBUS_SESSION_BUS_ADDRESS", "")), CaptureTool::Grim),
        (
            Some(("HYPRLAND_INSTANCE_SIGNATURE", "nested")),
            CaptureTool::Grim,
        ),
        (Some(("SWAYSOCK", "socket")), CaptureTool::Grim),
        (Some(("XDG_CURRENT_DESKTOP", "sway")), CaptureTool::Grim),
        (Some(("DESKTOP_SESSION", "plasma")), CaptureTool::KWin),
        (Some(("KDE_FULL_SESSION", "true")), CaptureTool::KWin),
    ] {
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .env_clear()
            .env("TMPDIR", std::env::temp_dir())
            .env("DBUS_SESSION_BUS_ADDRESS", "unix:path=/dev/null")
            .envs(env)
            .env(CHILD, expected.name())
            .args([
                "--exact",
                "stripped_environment_prefers_portal_only_with_session_bus",
                "--test-threads=1",
                "-q",
            ])
            .status()
            .unwrap();
        assert!(status.success(), "{env:?}");
    }
}

#[cfg(feature = "wayland")]
#[tokio::test]
async fn a_pin_without_an_observation_never_queries_hyprland() {
    use deskdive::desktop::{
        CheckResult, ObservationRef, SurfaceEvidence, TargetBinding, WindowIdentity,
        wayland::WaylandDesktop,
    };
    const CHILD: &str = "DESKDIVE_HYPR_PIN";
    if std::env::var_os(CHILD).is_none() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("monitors.json"),
            r#"[{"name":"DP-1","x":0,"y":0,"width":64,"height":32,"scale":1,"transform":0}]"#,
        )
        .unwrap();
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .env_clear()
            .env("TMPDIR", std::env::temp_dir())
            .env("XDG_RUNTIME_DIR", dir.path())
            .env(CHILD, "1")
            .env("HYPRLAND_INSTANCE_SIGNATURE", "isolated")
            .args([
                "--exact",
                "a_pin_without_an_observation_never_queries_hyprland",
                "--test-threads=1",
                "-q",
            ])
            .status()
            .unwrap();
        assert!(status.success());
        return;
    }
    let runtime = std::env::var_os("XDG_RUNTIME_DIR").unwrap();
    let requests = hyprland::serve(runtime.as_ref(), "isolated");
    let desktop = WaylandDesktop::with_settings(&ControlSettings {
        wayland_input: true,
        wayland_monitor: true,
        ..Default::default()
    })
    .unwrap();
    // One probe for initial monitor discovery. Neither a forged foreground
    // nor an unanchored Wait may trigger another compositor command.
    assert_eq!(*requests.lock().unwrap(), ["j/monitors"]);
    let window = WindowIdentity {
        id: "0x1".into(),
        app: None,
        process_id: None,
        lifetime: None,
    };
    for anchor in [Some((1, 1)), None] {
        let target = TargetBinding {
            observation: ObservationRef {
                surface_id: 1,
                observation_id: 1.try_into().unwrap(),
            },
            evidence: SurfaceEvidence {
                binding: desktop.binding().reference,
                topology_revision: 1,
                layout_revision: 1,
                source_revision: 0,
                foreground: Some(window.clone()),
                geometry: None,
                hit: Some(window.clone()),
            },
            anchor,
        };
        assert!(!desktop.capabilities().input_injection);
        assert_eq!(desktop.preflight(&target).await, CheckResult::Unavailable);
    }
    assert_eq!(*requests.lock().unwrap(), ["j/monitors"]);
    // A hit test does ask, but this layout was never observed.
    assert!(desktop.hit_window((1, 1), &window).is_none());
}

#[cfg(feature = "wayland")]
#[path = "fixtures/hyprland.rs"]
mod hyprland;

#[cfg(feature = "wayland")]
#[path = "fixtures/wayland_remote/raw.rs"]
mod raw;
