use super::*;
use crate::control::HeldInputState;
use tokio::sync::watch;

fn monitor() -> MonitorInfo {
    MonitorInfo {
        id: "monitor".into(),
        bounds: Rect {
            x: -20,
            y: 6,
            width: 20,
            height: 10,
        },
        work_area: None,
        primary: true,
        scale_factor: 2.0,
    }
}

fn proof() -> WaylandEvidence {
    WaylandEvidence {
        live_takeover: Some(InterventionCapability {
            source: InterventionSource::Evdev,
            relinquishment_bound: Duration::from_millis(100),
        }),
        compositor_authorized: true,
        pointer_verified: true,
        release_verified: true,
        ..Default::default()
    }
}

#[tokio::test]
async fn uncertain_down_is_reserved_and_failed_compensation_remains_retryable() {
    for held in [
        RemoteHeld::Button(MouseButton::Left),
        RemoteHeld::Keycode(29),
        RemoteHeld::Keysym(0x100754c),
    ] {
        let (health, rx) = watch::channel(MonitorHealth::Live);
        let (remote, worker) = Remote::new(rx, proof());
        remote.set_monitor(Some(monitor()));
        let (calls, mut observed) = tokio::sync::mpsc::unbounded_channel();
        let peer = move |event: Notify| {
            let (tx, rx) = tokio::sync::oneshot::channel();
            calls.send((event, tx)).unwrap();
            async move { rx.await.unwrap() }
        };
        let task = tokio::spawn(worker.run(peer));
        let mut request = std::pin::pin!(remote.dispatch(Notify::Down(held)));
        let (down, fail) = tokio::select! {
            _ = &mut request => panic!("did not await the down"),
            event = observed.recv() => event.unwrap(),
        };
        assert_eq!(down, Notify::Down(held));
        assert_eq!(remote.held_inputs().state, HeldInputState::ReleasePending);
        fail.send(Err(uncertain())).unwrap();
        let (up, fail) = observed.recv().await.unwrap();
        assert_eq!(up, Notify::Up(held));
        fail.send(Err(uncertain())).unwrap();
        assert!(request.await.is_err());
        assert!(!remote.held_inputs().clear());
        let release = remote.release();
        let (up, reply) = observed.recv().await.unwrap();
        assert_eq!(up, Notify::Up(held));
        reply.send(Ok(())).unwrap();
        release.await.unwrap();
        assert!(remote.held_inputs().clear());
        drop(health);
        task.await.unwrap();
    }
}

#[tokio::test(start_paused = true)]
async fn priority_release_and_monitor_loss_bypass_a_stalled_down_and_discard_backlog() {
    for lost in [false, true] {
        let (health, rx) = watch::channel(MonitorHealth::Live);
        let (remote, worker) = Remote::new(rx, proof());
        remote.set_monitor(Some(monitor()));
        let first = RemoteHeld::Keycode(29);
        let second = RemoteHeld::Button(MouseButton::Right);
        let (calls, mut observed) = queue::unbounded_channel();
        let task = tokio::spawn(worker.run(move |event| {
            calls.send(event).unwrap();
            async move {
                if event == Notify::Down(second) {
                    std::future::pending::<()>().await;
                }
                Ok(())
            }
        }));
        remote.dispatch(Notify::Down(first)).await.unwrap();
        assert_eq!(observed.recv().await, Some(Notify::Down(first)));
        let mut stalled = std::pin::pin!(remote.dispatch(Notify::Down(second)));
        assert!(futures::poll!(&mut stalled).is_pending());
        assert_eq!(observed.recv().await, Some(Notify::Down(second)));
        let mut queued = std::pin::pin!(remote.dispatch(Notify::Motion(1., 2.)));
        assert!(futures::poll!(&mut queued).is_pending());
        let before = tokio::time::Instant::now();
        if lost {
            health.send_replace(MonitorHealth::Lost);
            assert!(!remote.state.caps().input_injection);
        } else {
            remote.release().await.unwrap();
        }
        assert_eq!(observed.recv().await, Some(Notify::Up(second)));
        assert_eq!(observed.recv().await, Some(Notify::Up(first)));
        assert_eq!(before.elapsed(), Duration::ZERO);
        assert!(stalled.await.is_err());
        assert!(matches!(queued.await, Err(DesktopError::Cancelled)));
        assert!(remote.held_inputs().clear());
        assert!(observed.try_recv().is_err());
        remote.stop();
        task.await.unwrap();
    }
}

#[test]
fn cached_geometry_and_live_health_are_independent_of_the_capture_lock() {
    let desktop = WaylandDesktop {
        tool: CaptureTool::Portal,
        monitor: watch::channel(MonitorHealth::Starting).0,
        purpose: PortalPurpose::RemoteDesktop,
        core: Arc::default(),
        current: Arc::default(),
    };
    let (remote, _worker) = Remote::new(desktop.monitor.subscribe(), proof());
    let input = InputDriver {
        core: desktop.core.clone(),
        remote: remote.clone(),
        native: None,
    };
    let mut driver = CaptureDriver::new(
        desktop.core.clone(),
        CaptureSession::Single {
            tool: CaptureTool::Grim,
            bounds: monitor().bounds,
        },
    );
    driver.input = Some(input.clone());
    let capture = driver.capture.clone();
    assert!(desktop.epoch().driver.set(driver).is_ok());
    let _busy = capture.lock().unwrap();
    assert!(!desktop.capabilities().input_injection);
    desktop.monitor.send_replace(MonitorHealth::Live);
    assert!(!desktop.capabilities().input_injection);
    remote.set_monitor(Some(monitor()));
    assert_eq!(input.monitors().unwrap(), vec![monitor()]);
    let caps = desktop.capabilities();
    assert!(caps.input_injection && caps.physical_input_monitoring);
    assert_eq!(caps.intervention.unwrap().source, InterventionSource::Evdev);
    assert!(!caps.keyboard_confirmation && !desktop.supports_hold());
    assert!(input.pointer().unwrap().is_none());
    desktop.monitor.send_replace(MonitorHealth::Lost);
    let caps = desktop.capabilities();
    assert!(
        !caps.input_injection && !caps.physical_input_monitoring && caps.intervention.is_none()
    );
    assert!(caps.capture);
}

#[test]
fn consent_alone_and_slow_takeover_cannot_enable_actuation() {
    let (health, rx) = watch::channel(MonitorHealth::Live);
    let mut slow = proof();
    slow.live_takeover.as_mut().unwrap().relinquishment_bound = Duration::from_millis(101);
    for evidence in [
        slow,
        WaylandEvidence {
            compositor_authorized: true,
            ..Default::default()
        },
    ] {
        let (remote, _worker) = Remote::new(rx.clone(), evidence);
        remote.set_monitor(Some(monitor()));
        assert!(!remote.state.caps().input_injection);
    }
    drop(health);
}

// Feed a known foreground into the real shared action runner without granting
// native Wayland a production identity, cursor or hit-test capability.
#[derive(Clone)]
struct Surface {
    desktop: FakeDesktop,
    remote: Remote,
    checks: Arc<std::sync::atomic::AtomicUsize>,
    drift_at: usize,
}

impl Driver for Surface {
    fn core(&self) -> &DesktopCore {
        self.desktop.core()
    }
    fn caps(&self) -> Capabilities {
        self.remote.state.caps()
    }
    fn monitors(&self) -> Result<Vec<MonitorInfo>, DesktopError> {
        self.desktop.monitors()
    }
    fn capture(&self, _: Rect) -> Result<RgbaImage, DesktopError> {
        unreachable!()
    }
    fn active_window(
        &self,
        _: &[String],
    ) -> Result<Option<(WindowInfo, WindowIdentity)>, DesktopError> {
        unreachable!()
    }
    fn pointer(&self) -> Result<Option<(i32, i32, bool, bool)>, DesktopError> {
        Ok(None)
    }
    fn move_to(&self, _: i32, _: i32) -> Outcome {
        Ok(())
    }
    fn button(&self, _: MouseButton, _: bool) -> Outcome {
        panic!("Calm press despite unknown pointer")
    }
    fn key(&self, _: &str, _: bool) -> Outcome {
        unreachable!()
    }
    fn wheel(&self, _: i32) -> Outcome {
        unreachable!()
    }
    fn input_events(&self) -> BoxStream<'static, Result<InputEvent, DesktopError>> {
        unreachable!()
    }
    fn preflight_target<'a>(&'a self, _: &'a TargetBinding) -> BoxFuture<'a, CheckResult> {
        let n = self
            .checks
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst)
            + 1;
        Box::pin(std::future::ready(if n == self.drift_at {
            CheckResult::Changed
        } else {
            CheckResult::Matched
        }))
    }
    async fn type_text(&self, text: &str, edge: &Action<'_, Self>) -> Outcome {
        self.remote.type_text(text, edge).await
    }
}

#[tokio::test(start_paused = true)]
async fn calm_does_not_infer_a_pointer_from_successful_motion() {
    let (remote, _) = Remote::new(watch::channel(MonitorHealth::Live).1, proof());
    let surface = Surface {
        desktop: FakeDesktop::new(),
        remote,
        checks: Arc::default(),
        drift_at: 0,
    };
    let frame = surface
        .desktop
        .observe(CaptureRequest::default())
        .await
        .unwrap();
    let result = surface
        .apply_paced(
            frame.observation_id,
            Primitive::Click {
                point: NormPoint { x: 0.5, y: 0.5 },
                button: MouseButton::Left,
                count: 1,
            },
            crate::control::ActionPacing::Calm,
            CancellationToken::new(),
        )
        .await;
    assert!(matches!(result, Err(DesktopError::Cancelled)));
}

#[tokio::test]
async fn preflight_each_scalar_and_report_only_a_dispatched_prefix() {
    use std::sync::atomic::{AtomicBool, Ordering};
    for (drift_at, count) in [(2, 0), (3, 1), (4, 2), (0, 3)] {
        let (_health, rx) = watch::channel(MonitorHealth::Live);
        let (remote, worker) = Remote::new(rx, proof());
        remote.set_monitor(Some(monitor()));
        let (calls, mut received) = queue::unbounded_channel();
        let task = tokio::spawn(worker.run(move |event| {
            calls.send(event).unwrap();
            std::future::ready(Ok(()))
        }));
        let surface = Surface {
            desktop: FakeDesktop::new(),
            remote,
            checks: Arc::default(),
            drift_at,
        };
        let frame = surface
            .desktop
            .observe(CaptureRequest::default())
            .await
            .unwrap();
        let pin = TargetBinding {
            observation: ObservationRef {
                surface_id: 1,
                observation_id: frame.observation_id.try_into().unwrap(),
            },
            evidence: SurfaceEvidence {
                binding: surface.binding().reference,
                topology_revision: 0,
                layout_revision: 0,
                source_revision: 0,
                foreground: surface.window_identity(&frame),
                geometry: None,
                hit: None,
            },
            anchor: None,
        };
        let sent = Arc::new(AtomicBool::new(false));
        let result = <dyn DesktopBackend>::with_target(
            pin,
            tokio::time::Instant::now() + Duration::from_secs(2),
            sent.clone(),
            surface.apply(
                frame.observation_id,
                Primitive::Text("é界🦀".into()),
                CancellationToken::new(),
            ),
        )
        .await;
        if drift_at == 0 {
            result.unwrap();
        } else {
            assert!(matches!(
                result,
                Err(DesktopError::Preflight(RefusalCode::StaleTarget))
            ));
        }
        assert_eq!(sent.load(Ordering::SeqCst), count != 0);
        for code in [0xe9, 0x0100_754c, 0x0101_f980].into_iter().take(count) {
            let held = RemoteHeld::Keysym(code);
            assert_eq!(received.try_recv().unwrap(), Notify::Down(held));
            assert_eq!(received.try_recv().unwrap(), Notify::Up(held));
        }
        assert!(received.try_recv().is_err());
        assert!(surface.remote.held_inputs().clear());
        surface.remote.stop();
        task.await.unwrap();
    }
}

#[tokio::test]
async fn text_with_a_control_character_is_refused_whole() {
    let (_health, rx) = watch::channel(MonitorHealth::Live);
    let (remote, worker) = Remote::new(rx, proof());
    remote.set_monitor(Some(monitor()));
    let (calls, mut received) = queue::unbounded_channel();
    let task = tokio::spawn(worker.run(move |event| {
        calls.send(event).unwrap();
        std::future::ready(Ok(()))
    }));
    let surface = Surface {
        desktop: FakeDesktop::new(),
        remote,
        checks: Arc::default(),
        drift_at: 0,
    };
    let frame = surface
        .desktop
        .observe(CaptureRequest::default())
        .await
        .unwrap();
    for text in ["ab\n", "ab\tc", "ab\u{7f}"] {
        let result = surface
            .apply(
                frame.observation_id,
                Primitive::Text(text.into()),
                CancellationToken::new(),
            )
            .await;
        assert!(matches!(
            result,
            Err(DesktopError::Preflight(RefusalCode::PreflightUnavailable))
        ));
    }
    assert!(received.try_recv().is_err());
    surface.remote.stop();
    task.await.unwrap();
}

#[tokio::test(start_paused = true)]
async fn one_unanswered_up_does_not_delay_releasing_other_edges() {
    let (_health, rx) = watch::channel(MonitorHealth::Live);
    let (remote, worker) = Remote::new(rx, proof());
    remote.set_monitor(Some(monitor()));
    let modifier = RemoteHeld::Keycode(29);
    let button = RemoteHeld::Button(MouseButton::Right);
    let (sent, mut ups) = queue::unbounded_channel();
    let task = tokio::spawn(worker.run(move |event| {
        if let Notify::Up(input) = event {
            sent.send(input).unwrap();
        }
        async move {
            if event == Notify::Up(button) {
                std::future::pending::<()>().await;
            }
            Ok(())
        }
    }));
    remote.dispatch(Notify::Down(modifier)).await.unwrap();
    remote.dispatch(Notify::Down(button)).await.unwrap();
    let start = tokio::time::Instant::now();
    let release = remote.release();
    assert_eq!(ups.recv().await, Some(button));
    assert_eq!(ups.recv().await, Some(modifier));
    assert_eq!(start.elapsed(), Duration::ZERO);
    assert!(release.await.is_err());
    assert_eq!(
        remote.held_inputs().unresolved,
        vec![HeldInput::Button(MouseButton::Right)]
    );
    remote.stop();
    task.await.unwrap();
}

#[tokio::test(start_paused = true)]
async fn abort_during_text_down_compensates_without_another_character() {
    let (_health, rx) = watch::channel(MonitorHealth::Live);
    let (remote, worker) = Remote::new(rx, proof());
    remote.set_monitor(Some(monitor()));
    let (calls, mut observed) = queue::unbounded_channel();
    let task = tokio::spawn(worker.run(move |event| {
        calls.send(event).unwrap();
        async move {
            if matches!(event, Notify::Down(_)) {
                std::future::pending::<()>().await;
            }
            Ok(())
        }
    }));
    let surface = Surface {
        desktop: FakeDesktop::new(),
        remote,
        checks: Arc::default(),
        drift_at: 0,
    };
    let frame = surface
        .desktop
        .observe(CaptureRequest::default())
        .await
        .unwrap();
    let cancel = CancellationToken::new();
    let mut action = surface.apply(
        frame.observation_id,
        Primitive::Text("ab".into()),
        cancel.clone(),
    );
    let a = RemoteHeld::Keysym(0x61);
    tokio::select! {
        _ = &mut action => panic!("expected pending down"),
        event = observed.recv() => assert_eq!(event, Some(Notify::Down(a))),
    }
    cancel.cancel();
    assert!(matches!(action.await, Err(DesktopError::Cancelled)));
    assert_eq!(observed.recv().await, Some(Notify::Up(a)));
    assert!(surface.remote.held_inputs().clear());
    assert!(observed.try_recv().is_err());
    surface.remote.stop();
    task.await.unwrap();
}
