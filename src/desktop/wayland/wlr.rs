//! Pointer input for Hyprland over `zwlr_virtual_pointer_v1`. `Worker` keeps
//! the safety rules. This module only delivers one event at a time and reports
//! whether the compositor processed it.
use super::hyprland::Hyprland;
use super::remote::{Notify, Remote, RemoteHeld, uncertain};
use super::*;
use std::os::fd::AsRawFd;
use tokio::sync::{oneshot, watch};
use wayland_client::{
    Connection, Dispatch, EventQueue, Proxy, QueueHandle, backend::WaylandError, delegate_noop,
    protocol::wl_callback, protocol::wl_registry,
};
use wire::wl_pointer::{Axis, AxisSource, ButtonState};
use wire::zwlr_virtual_pointer_manager_v1::ZwlrVirtualPointerManagerV1 as Manager;
use wire::zwlr_virtual_pointer_v1::ZwlrVirtualPointerV1 as VirtualPointer;

mod wire {
    #![allow(
        dead_code,
        non_camel_case_types,
        non_snake_case,
        non_upper_case_globals,
        unused_imports,
        unused_variables,
        clippy::all
    )]
    use wayland_client;
    pub use wayland_client::protocol::wl_pointer;
    use wayland_client::protocol::*;

    pub mod __interfaces {
        use wayland_client::protocol::__interfaces::*;
        wayland_scanner::generate_interfaces!("./protocols/wlr-virtual-pointer-unstable-v1.xml");
    }

    use self::__interfaces::*;

    wayland_scanner::generate_client_code!("./protocols/wlr-virtual-pointer-unstable-v1.xml");
}

/// A stalled event and the release that follows it must fit in 100 ms.
const EVENT_LIMIT: Duration = Duration::from_millis(40);
const OPEN_LIMIT: Duration = Duration::from_secs(1);
const EXTENT: u32 = 100_000;
/// Axis distance of one wheel step, as libinput reports it.
const WHEEL_STEP: f64 = 15.;

#[derive(Default)]
struct State {
    manager: Option<(u32, u32)>,
    synced: u32,
}

impl Dispatch<wl_registry::WlRegistry, ()> for State {
    fn event(
        state: &mut Self,
        _: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_registry::Event::Global {
            name,
            interface,
            version,
        } = event
            && interface == Manager::interface().name
        {
            state.manager = Some((name, version));
        }
    }
}

// The serial tells this answer from one that an earlier event gave up on.
impl Dispatch<wl_callback::WlCallback, u32> for State {
    fn event(
        state: &mut Self,
        _: &wl_callback::WlCallback,
        event: wl_callback::Event,
        serial: &u32,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if matches!(event, wl_callback::Event::Done { .. }) {
            state.synced = *serial;
        }
    }
}

delegate_noop!(State: Manager);
delegate_noop!(State: VirtualPointer);

enum Failure {
    /// No answer in time. The event may still be processed later.
    Late,
    Lost(String),
}

struct Link {
    connection: Connection,
    queue: EventQueue<State>,
    state: State,
    serial: u32,
}

impl Link {
    fn new(connection: Connection) -> Self {
        Self {
            queue: connection.new_event_queue(),
            connection,
            state: State::default(),
            serial: 0,
        }
    }

    /// Bind nothing. `None` means the compositor lacks the protocol.
    fn discover(
        &mut self,
        deadline: Instant,
    ) -> Result<Option<(wl_registry::WlRegistry, u32, u32)>, Failure> {
        let registry = self
            .connection
            .display()
            .get_registry(&self.queue.handle(), ());
        self.sync(deadline)?;
        Ok(self.state.manager.map(|(name, v)| (registry, name, v)))
    }

    /// Returns once the compositor has processed everything sent before.
    fn sync(&mut self, deadline: Instant) -> Result<(), Failure> {
        let lost = |error: &dyn std::fmt::Display| Failure::Lost(error.to_string());
        self.serial += 1;
        self.connection
            .display()
            .sync(&self.queue.handle(), self.serial);
        loop {
            let blocked = match self.connection.flush() {
                Ok(()) => false,
                Err(WaylandError::Io(e)) if e.kind() == std::io::ErrorKind::WouldBlock => true,
                Err(error) => return Err(lost(&error)),
            };
            self.queue
                .dispatch_pending(&mut self.state)
                .map_err(|e| lost(&e))?;
            if self.state.synced == self.serial {
                return Ok(());
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(Failure::Late);
            }
            let Some(guard) = self.queue.prepare_read() else {
                continue;
            };
            let mut fd = libc::pollfd {
                fd: guard.connection_fd().as_raw_fd(),
                events: libc::POLLIN | if blocked { libc::POLLOUT } else { 0 },
                revents: 0,
            };
            let millis = left.as_millis().clamp(1, i32::MAX as u128) as i32;
            // SAFETY: fd is one valid entry for the duration of the call, and
            // the guard keeps its descriptor open.
            if unsafe { libc::poll(&mut fd, 1, millis) } < 0 {
                let error = std::io::Error::last_os_error();
                if error.kind() != std::io::ErrorKind::Interrupted {
                    return Err(lost(&error));
                }
            } else if fd.revents & !libc::POLLOUT != 0 {
                match guard.read() {
                    Ok(_) => {}
                    Err(WaylandError::Io(e))
                        if matches!(
                            e.kind(),
                            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::Interrupted
                        ) => {}
                    Err(error) => return Err(lost(&error)),
                }
            }
        }
    }
}

struct Pointer {
    link: Link,
    device: VirtualPointer,
    started: Instant,
}

impl Pointer {
    fn open(connection: Connection, deadline: Instant) -> Result<Self, DesktopError> {
        let failed = |failure| {
            DesktopError::Unavailable(match failure {
                Failure::Late => "the compositor did not answer in time".into(),
                Failure::Lost(error) => error,
            })
        };
        let mut link = Link::new(connection);
        let (registry, name, version) =
            link.discover(deadline).map_err(failed)?.ok_or_else(|| {
                DesktopError::Unavailable("zwlr_virtual_pointer_manager_v1 is missing".into())
            })?;
        let handle = link.queue.handle();
        let manager: Manager = registry.bind(name, version.min(2), &handle, ());
        let device = manager.create_virtual_pointer(None, &handle, ());
        link.sync(deadline).map_err(failed)?;
        Ok(Self {
            link,
            device,
            started: Instant::now(),
        })
    }

    fn send(&mut self, event: Notify) -> Result<(), Failure> {
        let time = self.started.elapsed().as_millis() as u32;
        match event {
            Notify::Motion(x, y) => {
                let scaled = |v: f64| (v.clamp(0., 1.) * f64::from(EXTENT)).round() as u32;
                self.device
                    .motion_absolute(time, scaled(x), scaled(y), EXTENT, EXTENT);
            }
            Notify::Down(RemoteHeld::Button(button)) => {
                self.device.button(time, code(button), ButtonState::Pressed);
            }
            Notify::Up(RemoteHeld::Button(button)) => {
                self.device
                    .button(time, code(button), ButtonState::Released);
            }
            Notify::Wheel(steps) => {
                let axis = Axis::VerticalScroll;
                let distance = WHEEL_STEP * f64::from(steps);
                self.device.axis_source(AxisSource::Wheel);
                self.device.axis(time, axis, distance);
                self.device.axis_discrete(time, axis, distance, steps);
            }
            // `Sender` refuses keys.
            Notify::Down(_) | Notify::Up(_) => return Ok(()),
        }
        self.device.frame();
        self.link.sync(Instant::now() + EVENT_LIMIT)
    }
}

impl Drop for Pointer {
    fn drop(&mut self) {
        self.device.destroy();
        let _ = self.link.connection.flush();
    }
}

// linux/input-event-codes.h
fn code(button: MouseButton) -> u32 {
    match button {
        MouseButton::Left => 0x110,
        MouseButton::Right => 0x111,
        MouseButton::Middle => 0x112,
    }
}

struct Job {
    event: Notify,
    reply: oneshot::Sender<Result<(), DesktopError>>,
}

struct Sender {
    jobs: mpsc::Sender<Job>,
}

impl Sender {
    fn start(
        connect: impl FnOnce() -> Result<Connection, DesktopError> + Send + 'static,
    ) -> Result<Self, DesktopError> {
        let (jobs, queue) = mpsc::channel::<Job>();
        let (ready, started) = mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("deskdive-pointer".into())
            .spawn(move || {
                // Connecting can block on a stalled compositor. The caller
                // stops waiting, and the closed channel ends this thread.
                let opened = connect().and_then(|c| Pointer::open(c, Instant::now() + OPEN_LIMIT));
                let mut pointer = match opened {
                    Ok(pointer) => pointer,
                    Err(error) => {
                        let _ = ready.send(Err(error));
                        return;
                    }
                };
                if ready.send(Ok(())).is_err() {
                    return;
                }
                while let Ok(Job { event, reply }) = queue.recv() {
                    let result = match pointer.send(event) {
                        Ok(()) => Ok(()),
                        Err(Failure::Late) => Err(uncertain()),
                        Err(Failure::Lost(error)) => {
                            tracing::warn!("Wayland pointer connection lost: {error}");
                            return;
                        }
                    };
                    let _ = reply.send(result);
                }
            })
            .map_err(|e| DesktopError::Backend(format!("cannot start pointer thread: {e}")))?;
        started
            .recv_timeout(OPEN_LIMIT * 2 + Duration::from_millis(250))
            .map_err(|_| {
                DesktopError::Unavailable("the compositor did not answer in time".into())
            })??;
        Ok(Self { jobs })
    }

    /// `None` once the connection is gone. Requests are sent in call order,
    /// even if the caller drops the returned future.
    fn notify(
        &self,
        event: Notify,
    ) -> impl Future<Output = Option<Result<(), DesktopError>>> + Send + 'static {
        let answer = match event {
            Notify::Down(RemoteHeld::Keycode(_) | RemoteHeld::Keysym(_)) => {
                Err(Some(Err(keyboard_unavailable())))
            }
            // No key was ever pressed.
            Notify::Up(RemoteHeld::Keycode(_) | RemoteHeld::Keysym(_)) => Err(Some(Ok(()))),
            event => {
                let (reply, answer) = oneshot::channel();
                self.jobs
                    .send(Job { event, reply })
                    .map(|()| answer)
                    .map_err(|_| None)
            }
        };
        async move {
            match answer {
                Ok(answer) => answer.await.ok(),
                Err(known) => known,
            }
        }
    }
}

pub(super) fn keyboard_unavailable() -> DesktopError {
    DesktopError::Unavailable("Keyboard input on Hyprland".into())
}

/// Pointer input that outlives capture epochs. The last clone releases every
/// button and closes the connection.
pub(super) struct Session {
    pub hyprland: Arc<Hyprland>,
    remote: Remote,
    /// Closed when the worker has finished its last release.
    done: Mutex<mpsc::Receiver<()>>,
}

impl Session {
    /// Callers have checked that the user opted in to input and monitoring.
    pub fn open(
        hyprland: Arc<Hyprland>,
        layout: &[WaylandMonitor],
        health: watch::Receiver<MonitorHealth>,
    ) -> Result<Self, DesktopError> {
        let sender = Sender::start(|| {
            Connection::connect_to_env().map_err(|e| DesktopError::Unavailable(e.to_string()))
        })?;
        // Both sockets come from the environment, and a nested compositor can
        // inherit the parent's. Checks and clicks must reach the same one.
        if !hyprland.has_monitors(layout) {
            return Err(DesktopError::Unavailable(
                "Hyprland reports other monitors than the Wayland display".into(),
            ));
        }
        let pointer_verified = hyprland.cursor().is_some();
        let evidence = WaylandEvidence {
            compositor_authorized: true,
            pointer_verified,
            // `Sender` acknowledges every release with its own sync, and one
            // has just completed for this device. A test release could end a
            // drag of the user.
            release_verified: true,
            live_takeover: Some(InterventionCapability {
                source: InterventionSource::Evdev,
                relinquishment_bound: Duration::from_millis(100),
            }),
            ..Default::default()
        };
        let session = Self::run(hyprland, health, evidence, sender)?;
        session.remote.set_layout(Some(layout));
        Ok(session)
    }

    fn run(
        hyprland: Arc<Hyprland>,
        health: watch::Receiver<MonitorHealth>,
        evidence: WaylandEvidence,
        sender: Sender,
    ) -> Result<Self, DesktopError> {
        let (remote, worker) = Remote::new(health, evidence);
        let (finished, done) = mpsc::sync_channel(0);
        let runtime = capture_runtime()?;
        let input = remote.clone();
        std::thread::Builder::new()
            .name("deskdive-pointer-queue".into())
            .spawn(move || {
                let _finished: mpsc::SyncSender<()> = finished;
                runtime.block_on(worker.run(|event| {
                    let answer = sender.notify(event);
                    let input = &input;
                    async move {
                        answer.await.unwrap_or_else(|| {
                            input.stop();
                            Err(uncertain())
                        })
                    }
                }));
            })
            .map_err(|e| DesktopError::Backend(format!("cannot start pointer queue: {e}")))?;
        Ok(Self {
            hyprland,
            remote,
            done: Mutex::new(done),
        })
    }

    pub fn driver(self, core: Arc<DesktopCore>) -> remote::InputDriver {
        remote::InputDriver {
            core,
            remote: self.remote.clone(),
            pointer: Some(Arc::new(self)),
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.remote.stop();
        // The process may exit next. Give the releases their full 100 ms.
        let _ = self
            .done
            .lock()
            .unwrap()
            .recv_timeout(Duration::from_millis(150));
    }
}

/// Whether the compositor offers virtual pointers. `None` if it did not answer.
pub(super) fn probe() -> Option<bool> {
    let (result, answer) = mpsc::sync_channel(1);
    std::thread::spawn(move || {
        let found = Connection::connect_to_env().ok().and_then(|connection| {
            let deadline = Instant::now() + OPEN_LIMIT;
            Some(Link::new(connection).discover(deadline).ok()?.is_some())
        });
        let _ = result.send(found);
    });
    answer.recv_timeout(OPEN_LIMIT * 2).ok().flatten()
}

#[cfg(test)]
#[path = "../../../tests/fixtures/wayland_remote/wlr.rs"]
mod tests;
