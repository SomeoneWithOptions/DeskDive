//! Portal input uses the authorizing connection, Hyprland its own virtual
//! devices. Both share this queue. The capture mutex is never
//! acquired by admission, input delivery, takeover or compensation.
use super::*;
use crate::control::{HeldInput, HeldInputState, HeldInputs, RefusalCode};
use tokio::sync::{mpsc as queue, oneshot, watch};

type Outcome = Result<(), DesktopError>;
const CALL_LIMIT: Duration = Duration::from_millis(100);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RemoteHeld {
    Button(MouseButton),
    Keycode(i32),
    Keysym(i32),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Notify {
    Down(RemoteHeld),
    Up(RemoteHeld),
    /// Stream pixels for the portal, a fraction of the layout for Hyprland.
    Motion(f64, f64),
    /// Positive steps scroll down.
    Wheel(i32),
}

pub(super) fn uncertain() -> DesktopError {
    DesktopError::Backend("Wayland input delivery uncertain".into())
}

/// What a screenshot pixel maps to.
#[derive(Clone)]
enum Geometry {
    Stream(MonitorInfo),
    Layout(Vec<WaylandMonitor>),
}

struct RemoteState {
    health: watch::Receiver<MonitorHealth>,
    evidence: WaylandEvidence,
    geometry: Mutex<Option<Geometry>>,
    held: Mutex<Vec<RemoteHeld>>,
    stop: CancellationToken,
}

impl RemoteState {
    fn caps(&self) -> Capabilities {
        let live = *self.health.borrow() == MonitorHealth::Live;
        let mut proof = self.evidence;
        proof.live_takeover = proof
            .live_takeover
            .filter(|p| live && p.relinquishment_bound <= CALL_LIMIT);
        proof.compositor_authorized &=
            !self.stop.is_cancelled() && self.geometry.lock().unwrap().is_some();
        let mut caps = proof.capabilities(true);
        caps.physical_input_monitoring = live;
        caps
    }

    fn reserve(&self, event: Notify) -> Outcome {
        if let Notify::Up(_) = event {
            return Ok(());
        }
        if !self.caps().input_injection {
            return Err(unavailable());
        }
        if let Notify::Down(input) = event {
            let mut held = self.held.lock().unwrap();
            if held.contains(&input) {
                return Err(DesktopError::InvalidInput("duplicate Wayland down".into()));
            }
            held.push(input);
        }
        Ok(())
    }
}

struct Request {
    event: Notify,
    reply: Box<dyn FnOnce(Outcome) + Send>,
}

#[derive(Clone)]
pub(super) struct Remote {
    state: Arc<RemoteState>,
    ordinary: queue::Sender<Request>,
    priority: queue::UnboundedSender<oneshot::Sender<Outcome>>,
}

pub(super) struct Worker {
    state: Arc<RemoteState>,
    ordinary: queue::Receiver<Request>,
    priority: queue::UnboundedReceiver<oneshot::Sender<Outcome>>,
}

impl Remote {
    pub fn new(
        health: watch::Receiver<MonitorHealth>,
        evidence: WaylandEvidence,
    ) -> (Self, Worker) {
        let state = Arc::new(RemoteState {
            health,
            evidence,
            geometry: Mutex::default(),
            held: Mutex::default(),
            stop: CancellationToken::new(),
        });
        let (ordinary, input) = queue::channel(1);
        let (priority, release) = queue::unbounded_channel();
        (
            Self {
                state: state.clone(),
                ordinary,
                priority,
            },
            Worker {
                state,
                ordinary: input,
                priority: release,
            },
        )
    }

    pub fn set_monitor(&self, monitor: Option<MonitorInfo>) {
        *self.state.geometry.lock().unwrap() = monitor.map(Geometry::Stream);
    }

    pub fn set_layout(&self, monitors: Option<&[WaylandMonitor]>) {
        let layout = monitors.filter(|m| !m.is_empty());
        *self.state.geometry.lock().unwrap() = layout.map(|m| Geometry::Layout(m.to_vec()));
    }

    fn geometry(&self) -> Result<Geometry, DesktopError> {
        let geometry = self.state.geometry.lock().unwrap();
        geometry.clone().ok_or_else(unavailable)
    }

    fn holds(&self, input: RemoteHeld) -> bool {
        self.state.held.lock().unwrap().contains(&input)
    }

    pub fn stop(&self) {
        self.state.stop.cancel();
    }

    pub fn held_inputs(&self) -> HeldInputs {
        let mut inputs = HeldInputs::default();
        for input in self.state.held.lock().unwrap().iter() {
            inputs.state = HeldInputState::ReleasePending;
            inputs.unresolved.push(match input {
                RemoteHeld::Button(button) => HeldInput::Button(*button),
                // Do not disclose text or raw key identities in receipts.
                _ => HeldInput::Key("Key".into()),
            });
        }
        inputs
    }

    fn submit(&self, event: Notify, reply: impl FnOnce(Outcome) + Send + 'static) -> Outcome {
        self.ordinary
            .try_send(Request {
                event,
                reply: Box::new(reply),
            })
            .map_err(|_| unavailable())
    }

    // Driver's button/key/motion methods are synchronous. The portal has its
    // own runtime, so waiting for one reply never needs the caller's reactor.
    fn send(&self, event: Notify) -> Outcome {
        if let Notify::Up(input) = event
            && !self.holds(input)
        {
            return Ok(());
        }
        let (tx, rx) = mpsc::sync_channel(1);
        self.submit(event, move |answer| {
            let _ = tx.send(answer);
        })?;
        rx.recv_timeout(CALL_LIMIT).unwrap_or_else(|_| {
            drop(self.release());
            Err(uncertain())
        })
    }

    async fn dispatch(&self, event: Notify) -> Outcome {
        let (tx, rx) = oneshot::channel();
        self.submit(event, move |answer| {
            let _ = tx.send(answer);
        })?;
        rx.await.unwrap_or_else(|_| Err(uncertain()))
    }

    // Enqueue before returning a future, even if the caller cannot await it.
    pub fn release(&self) -> impl Future<Output = Outcome> + Send + 'static {
        let (tx, rx) = oneshot::channel();
        let _ = self.priority.send(tx);
        let state = self.state.clone();
        async move {
            match rx.await {
                Ok(result) => result,
                Err(_) if state.held.lock().unwrap().is_empty() => Ok(()),
                Err(_) => Err(uncertain()),
            }
        }
    }

    async fn type_text<D: Driver>(&self, text: &str, edge: &Action<'_, D>) -> Outcome {
        // A cancelled future can disappear at either D-Bus await. Keep an
        // unconditional release armed until both edges have been acknowledged.
        struct Pending<'a>(Option<&'a Remote>);
        impl Drop for Pending<'_> {
            fn drop(&mut self) {
                if let Some(remote) = self.0 {
                    drop(remote.release());
                }
            }
        }
        // Refuse the whole text before the first character is typed.
        text.chars().try_for_each(|ch| keysym(ch).map(drop))?;
        for ch in text.chars() {
            edge.preflight().await?;
            let input = keysym(ch)?;
            if !self.state.caps().input_injection {
                return Err(DesktopError::Preflight(RefusalCode::InputUnavailable));
            }
            let (tx, rx) = oneshot::channel();
            self.submit(Notify::Down(input), move |result| {
                let _ = tx.send(result);
            })?;
            let mut pending = Pending(Some(self));
            // Cancellation after submission cannot establish non-delivery.
            edge.dispatched();
            rx.await.unwrap_or_else(|_| Err(uncertain()))?;
            self.dispatch(Notify::Up(input)).await?;
            pending.0 = None;
            tokio::task::yield_now().await;
        }
        Ok(())
    }
}

impl Worker {
    pub async fn run<F, Fut>(mut self, notify: F)
    where
        F: Fn(Notify) -> Fut,
        Fut: Future<Output = Outcome>,
    {
        let mut health = self.state.health.clone();
        health.borrow_and_update();
        loop {
            // Dropping the ordinary future can leave a down in flight. Its
            // reservation survives and is lifted on this same bus connection.
            let ack = tokio::select! {
                biased;
                _ = self.state.stop.cancelled() => break,
                change = health.changed() => {
                    if change.is_err() { break; }
                    None
                }
                request = self.priority.recv() => match request {
                    Some(ack) => Some(ack),
                    None => break,
                },
                _ = Self::ordinary(&self.state, &mut self.ordinary, &notify) => break,
            };
            while let Ok(request) = self.ordinary.try_recv() {
                (request.reply)(Err(DesktopError::Cancelled));
            }
            let result = Self::release_all(&self.state, &notify).await;
            if let Some(ack) = ack {
                let _ = ack.send(result);
            }
        }
        self.state.stop.cancel();
        let _ = Self::release_all(&self.state, &notify).await;
    }

    async fn ordinary<F, Fut>(state: &RemoteState, queue: &mut queue::Receiver<Request>, notify: &F)
    where
        F: Fn(Notify) -> Fut,
        Fut: Future<Output = Outcome>,
    {
        while let Some(Request { event, reply }) = queue.recv().await {
            if let Err(error) = state.reserve(event) {
                reply(Err(error));
                continue;
            }
            let result = match event {
                Notify::Up(input) => Self::lift(state, input, notify).await,
                _ => tokio::time::timeout(CALL_LIMIT, notify(event))
                    .await
                    .unwrap_or_else(|_| Err(uncertain())),
            };
            if result.is_err()
                && let Notify::Down(input) = event
            {
                let _ = Self::lift(state, input, notify).await;
            }
            reply(result);
        }
    }

    async fn lift<F, Fut>(state: &RemoteState, input: RemoteHeld, notify: &F) -> Outcome
    where
        F: Fn(Notify) -> Fut,
        Fut: Future<Output = Outcome>,
    {
        if !state.held.lock().unwrap().contains(&input) {
            return Ok(());
        }
        tokio::time::timeout(CALL_LIMIT, notify(Notify::Up(input)))
            .await
            .map_err(|_| uncertain())??;
        state.held.lock().unwrap().retain(|v| *v != input);
        Ok(())
    }

    async fn release_all<F, Fut>(state: &RemoteState, notify: &F) -> Outcome
    where
        F: Fn(Notify) -> Fut,
        Fut: Future<Output = Outcome>,
    {
        let held = state.held.lock().unwrap().clone();
        // Submit in reverse press order. One missing reply must not delay
        // sending the other ups, or suppress their individual acknowledgements.
        let releases = held
            .into_iter()
            .rev()
            .map(|input| Self::lift(state, input, notify));
        futures::future::join_all(releases)
            .await
            .into_iter()
            .collect()
    }
}

// XKB keysyms use Latin-1 directly and the Unicode range for other scalars.
// A control character needs editor-specific handling, never an implicit Return.
fn keysym(ch: char) -> Result<RemoteHeld, DesktopError> {
    if ch.is_control() {
        return Err(DesktopError::Preflight(RefusalCode::PreflightUnavailable));
    }
    let code = ch as i32;
    Ok(RemoteHeld::Keysym(if code <= 0xff {
        code
    } else {
        0x0100_0000 | code
    }))
}

fn key(name: &str) -> Result<RemoteHeld, DesktopError> {
    if let Some(ch) = name.chars().next()
        && ch.len_utf8() == name.len()
    {
        return keysym(ch);
    }
    // NotifyKeyboardKeycode uses Linux input-event-codes.h (no X11 offset).
    let code = match name.to_ascii_lowercase().as_str() {
        "esc" | "escape" => 1,
        "backspace" => 14,
        "tab" => 15,
        "enter" | "return" => 28,
        "ctrl" | "control" => 29,
        "shift" => 42,
        "alt" => 56,
        "space" => 57,
        "home" => 102,
        "up" => 103,
        "pageup" => 104,
        "left" => 105,
        "right" => 106,
        "end" => 107,
        "down" => 108,
        "pagedown" => 109,
        "insert" => 110,
        "delete" => 111,
        "meta" | "super" | "win" => 125,
        name => match name.strip_prefix('f').and_then(|n| n.parse::<i32>().ok()) {
            Some(n @ 1..=10) => 58 + n,
            Some(n @ 11..=12) => 76 + n,
            _ => return Err(DesktopError::InvalidInput("unsupported Wayland key".into())),
        },
    };
    Ok(RemoteHeld::Keycode(code))
}

#[derive(Clone)]
pub(super) struct InputDriver {
    pub core: Arc<DesktopCore>,
    pub remote: Remote,
    /// Virtual devices on Hyprland, with a live cursor and window checks.
    pub native: Option<Arc<wlr::Session>>,
}

impl InputDriver {
    /// Every character, before the first one is typed.
    pub fn check_text(&self, text: &str) -> Outcome {
        text.chars().try_for_each(|ch| {
            keysym(ch)?;
            if self.native.is_some() && !keymap::typable(ch) {
                return Err(wlr::untypable());
            }
            Ok(())
        })
    }
}

impl Driver for InputDriver {
    fn core(&self) -> &DesktopCore {
        &self.core
    }
    fn caps(&self) -> Capabilities {
        self.remote.state.caps()
    }
    fn monitors(&self) -> Result<Vec<MonitorInfo>, DesktopError> {
        Ok(match self.remote.geometry()? {
            Geometry::Stream(monitor) => vec![monitor],
            Geometry::Layout(monitors) => monitors.into_iter().map(|m| m.info).collect(),
        })
    }
    fn capture(&self, _: Rect) -> Result<RgbaImage, DesktopError> {
        Err(unavailable())
    }
    fn active_window(
        &self,
        _: &[String],
    ) -> Result<Option<(WindowInfo, WindowIdentity)>, DesktopError> {
        Ok(None)
    }
    fn pointer(&self) -> Result<Option<(i32, i32, bool, bool)>, DesktopError> {
        // Absolute motion is a request, not a live pointer sample.
        let Some(session) = &self.native else {
            return Ok(None);
        };
        let Geometry::Layout(monitors) = self.remote.geometry()? else {
            return Ok(None);
        };
        let held = |button| self.remote.holds(RemoteHeld::Button(button));
        Ok(session
            .hyprland
            .cursor()
            .and_then(|at| hyprland::pixel_at(&monitors, at))
            .map(|(x, y)| (x, y, held(MouseButton::Left), held(MouseButton::Right))))
    }
    fn move_to(&self, x: i32, y: i32) -> Outcome {
        let monitors = match self.remote.geometry()? {
            Geometry::Layout(monitors) => monitors,
            Geometry::Stream(monitor) => {
                let point = NormPoint::from_pixel(monitor.bounds, x, y)?;
                let logical = CoordinateMapper::new(vec![monitor])?.to_logical(None, point)?;
                return self.remote.send(Notify::Motion(logical.x, logical.y));
            }
        };
        let session = self.native.as_ref().ok_or_else(unavailable)?;
        let at = hyprland::logical_point(&monitors, (x, y))
            .ok_or_else(|| DesktopError::InvalidInput("Target outside active displays".into()))?;
        let all = logical_union(&monitors)?;
        self.remote.send(Notify::Motion(
            (at.0 - f64::from(all.x)) / f64::from(all.width),
            (at.1 - f64::from(all.y)) / f64::from(all.height),
        ))?;
        // Another layout, a pointer lock or the user's own mouse can leave the
        // cursor elsewhere. An error here stops the action before any press.
        if session.hyprland.cursor().is_some_and(|c| reached(at, c)) {
            Ok(())
        } else {
            Err(DesktopError::Backend(
                "The pointer did not reach the requested position".into(),
            ))
        }
    }
    fn preflight_target<'a>(&'a self, target: &'a TargetBinding) -> BoxFuture<'a, CheckResult> {
        let hyprland = self.native.as_ref().map(|s| s.hyprland.clone());
        check_target(self, hyprland, Some(&self.remote), target)
    }
    fn button(&self, button: MouseButton, pressed: bool) -> Outcome {
        let held = RemoteHeld::Button(button);
        self.remote.send(if pressed {
            Notify::Down(held)
        } else {
            Notify::Up(held)
        })
    }
    fn button_needs_release(&self, button: MouseButton) -> bool {
        self.remote.holds(RemoteHeld::Button(button))
    }
    fn key(&self, name: &str, pressed: bool) -> Outcome {
        let held = key(name)?;
        self.remote.send(if pressed {
            Notify::Down(held)
        } else {
            Notify::Up(held)
        })
    }
    fn key_needs_release(&self, name: &str) -> bool {
        key(name).is_ok_and(|held| self.remote.holds(held))
    }
    fn wheel(&self, delta: i32) -> Outcome {
        self.remote.send(Notify::Wheel(-delta.signum()))
    }
    async fn type_text(&self, text: &str, edge: &Action<'_, Self>) -> Outcome {
        edge.text_window()?;
        self.check_text(text)?;
        self.remote.type_text(text, edge).await
    }
    fn input_events(&self) -> BoxStream<'static, Result<InputEvent, DesktopError>> {
        Box::pin(futures::stream::pending())
    }
}

/// Hyprland reports whole logical units, so compare those. Allow one unit for
/// rounding on the way there.
fn reached((x, y): (f64, f64), cursor: (i32, i32)) -> bool {
    let near = |want: f64, got: i32| (want.floor() - f64::from(got)).abs() <= 1.;
    near(x, cursor.0) && near(y, cursor.1)
}

#[cfg(test)]
#[path = "../../../tests/fixtures/wayland_remote/remote.rs"]
mod tests;
