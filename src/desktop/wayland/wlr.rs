//! Pointer and keyboard input for Hyprland over `zwlr_virtual_pointer_v1` and
//! `zwp_virtual_keyboard_v1`. `Worker` keeps the safety rules. This module
//! only delivers one event at a time and reports whether the compositor
//! processed it. It never logs what is typed.
use super::hyprland::Hyprland;
use super::keymap::{self, Symbols};
use super::remote::{Notify, Remote, RemoteHeld, uncertain};
use super::*;
use keyboard_wire::zwp_virtual_keyboard_manager_v1::ZwpVirtualKeyboardManagerV1 as KeyboardManager;
use keyboard_wire::zwp_virtual_keyboard_v1::ZwpVirtualKeyboardV1 as VirtualKeyboard;
use pointer_wire::zwlr_virtual_pointer_manager_v1::ZwlrVirtualPointerManagerV1 as PointerManager;
use pointer_wire::zwlr_virtual_pointer_v1::ZwlrVirtualPointerV1 as VirtualPointer;
use std::io::Write;
use std::os::fd::{AsFd, AsRawFd, FromRawFd};
use tokio::sync::{oneshot, watch};
use wayland_client::protocol::wl_pointer::{Axis, AxisSource, ButtonState};
use wayland_client::{
    Connection, Dispatch, EventQueue, Proxy, QueueHandle, backend::WaylandError, delegate_noop,
    protocol::wl_callback, protocol::wl_keyboard::KeymapFormat, protocol::wl_registry,
    protocol::wl_seat::WlSeat,
};

macro_rules! wire {
    ($name:ident, $path:literal) => {
        mod $name {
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
            use wayland_client::protocol::*;

            pub mod __interfaces {
                use wayland_client::protocol::__interfaces::*;
                wayland_scanner::generate_interfaces!($path);
            }

            use self::__interfaces::*;

            wayland_scanner::generate_client_code!($path);
        }
    };
}

wire!(
    pointer_wire,
    "./protocols/wlr-virtual-pointer-unstable-v1.xml"
);
wire!(
    keyboard_wire,
    "./protocols/virtual-keyboard-unstable-v1.xml"
);

/// A stalled event and the release that follows it must fit in 100 ms.
const EVENT_LIMIT: Duration = Duration::from_millis(40);
const OPEN_LIMIT: Duration = Duration::from_secs(1);
const EXTENT: u32 = 100_000;
/// Axis distance of one wheel step, as libinput reports it.
const WHEEL_STEP: f64 = 15.;

#[derive(Default)]
struct State {
    pointer: Option<(u32, u32)>,
    keyboard: Option<u32>,
    seat: Option<u32>,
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
        {
            if interface == PointerManager::interface().name {
                state.pointer = Some((name, version));
            } else if interface == KeyboardManager::interface().name {
                state.keyboard = Some(name);
            } else if interface == WlSeat::interface().name {
                state.seat.get_or_insert(name);
            }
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

delegate_noop!(State: PointerManager);
delegate_noop!(State: VirtualPointer);
delegate_noop!(State: KeyboardManager);
delegate_noop!(State: VirtualKeyboard);
delegate_noop!(State: ignore WlSeat);

enum Failure {
    /// No answer in time. The event may still be processed later.
    Late,
    Lost(String),
    /// Nothing was sent.
    Refused(DesktopError),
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

    /// Fill `State` with what the compositor offers. Binds nothing.
    fn discover(&mut self, deadline: Instant) -> Result<wl_registry::WlRegistry, Failure> {
        let registry = self
            .connection
            .display()
            .get_registry(&self.queue.handle(), ());
        self.sync(deadline)?;
        Ok(registry)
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

/// One key that is down on a virtual keyboard. The release uses the same
/// device and code, whatever happened in between.
struct Press {
    input: RemoteHeld,
    device: VirtualKeyboard,
    code: u32,
    modifiers: u32,
}

struct Keyboard {
    manager: KeyboardManager,
    seat: WlSeat,
    /// Named keys, shortcuts and printable ASCII.
    base: VirtualKeyboard,
    /// Everything else. Hyprland keeps the first keymap of a keyboard, so a new
    /// character needs a new one.
    text: Option<VirtualKeyboard>,
    symbols: Symbols,
    held: Vec<Press>,
}

impl Keyboard {
    fn mask(&self) -> u32 {
        self.held.iter().fold(0, |mask, p| mask | p.modifiers)
    }

    fn press(
        &mut self,
        link: &mut Link,
        input: RemoteHeld,
        time: u32,
        deadline: Instant,
    ) -> Result<(), Failure> {
        let refused = |reason: &str| Failure::Refused(DesktopError::InvalidInput(reason.into()));
        let mut shift = false;
        let (device, code) = match input {
            RemoteHeld::Button(_) => return Ok(()),
            RemoteHeld::Keycode(code) => (self.base.clone(), code as u32),
            RemoteHeld::Keysym(symbol) => {
                let ch = character(symbol)
                    .filter(|ch| keymap::typable(*ch))
                    .ok_or_else(untypable)
                    .map_err(Failure::Refused)?;
                if let Some((code, shifted)) = keymap::ascii(ch) {
                    shift = shifted;
                    (self.base.clone(), code)
                } else if self.held.is_empty() {
                    self.text_key(link, ch, deadline)?
                } else {
                    // Its keyboard knows nothing of keys held on the other one.
                    return Err(refused("this character cannot be part of a shortcut"));
                }
            }
        };
        if self.held.iter().any(|p| p.device != device) {
            return Err(refused("this character cannot be part of a shortcut"));
        }
        if self.held.iter().any(|p| p.code == code) {
            return Err(refused("duplicate Wayland key"));
        }
        // Always, or an application with the same keymap keeps applying the
        // CapsLock of the user.
        let shifted = if shift { keymap::SHIFT } else { 0 };
        device.modifiers(self.mask() | shifted, 0, 0, 0);
        device.key(time, code, 1);
        let modifiers = if shift {
            keymap::SHIFT
        } else if device == self.base {
            keymap::modifier(code)
        } else {
            0
        };
        // Until its release is acknowledged, even if this answer is late.
        self.held.push(Press {
            input,
            device: device.clone(),
            code,
            modifiers,
        });
        if modifiers != 0 && !shift {
            device.modifiers(self.mask(), 0, 0, 0);
        }
        link.sync(deadline)
    }

    fn release(
        &mut self,
        link: &mut Link,
        input: RemoteHeld,
        time: u32,
        deadline: Instant,
    ) -> Result<(), Failure> {
        // A refused key was never pressed.
        let Some(index) = self.held.iter().position(|p| p.input == input) else {
            return Ok(());
        };
        let device = self.held[index].device.clone();
        device.key(time, self.held[index].code, 0);
        // A retry only waits for this again. It must not bring the modifier back.
        if std::mem::take(&mut self.held[index].modifiers) != 0 {
            device.modifiers(self.mask(), 0, 0, 0);
        }
        link.sync(deadline)?;
        self.held.remove(index);
        Ok(())
    }

    /// Call it only while no key is held.
    fn text_key(
        &mut self,
        link: &mut Link,
        ch: char,
        deadline: Instant,
    ) -> Result<(VirtualKeyboard, u32), Failure> {
        if let (Some(device), Some(code)) = (&self.text, self.symbols.code(ch)) {
            return Ok((device.clone(), code));
        }
        let symbols = self.symbols.with(ch);
        let device = create(link, &self.manager, &self.seat, &symbols.keymap())?;
        let ready = link.sync(deadline);
        if let Err(failure) = ready {
            device.destroy();
            return Err(failure);
        }
        if let Some(old) = self.text.replace(device.clone()) {
            old.destroy();
        }
        self.symbols = symbols;
        let code = self.symbols.code(ch).expect("just added");
        Ok((device, code))
    }
}

fn create(
    link: &Link,
    manager: &KeyboardManager,
    seat: &WlSeat,
    keymap: &str,
) -> Result<VirtualKeyboard, Failure> {
    let (file, size) = sealed(keymap)
        .map_err(|e| Failure::Refused(DesktopError::Backend(format!("Wayland keymap: {e}"))))?;
    let device = manager.create_virtual_keyboard(seat, &link.queue.handle(), ());
    // This duplicates the descriptor.
    device.keymap(KeymapFormat::XkbV1.into(), file.as_fd(), size);
    Ok(device)
}

/// Does not say which character it was.
pub(super) fn untypable() -> DesktopError {
    DesktopError::InvalidInput(
        "Hyprland input cannot type emoji and other characters above U+FFFF. Nothing was typed"
            .into(),
    )
}

/// Undo `remote::keysym`.
fn character(symbol: i32) -> Option<char> {
    let symbol = u32::try_from(symbol).ok()?;
    char::from_u32(symbol.checked_sub(0x0100_0000).unwrap_or(symbol))
}

/// A private read-only copy, with the terminating zero that XKB expects.
fn sealed(text: &str) -> std::io::Result<(std::fs::File, u32)> {
    // SAFETY: the name is NUL-terminated and a successful call returns a new fd.
    let fd = unsafe {
        libc::memfd_create(
            c"deskdive-keymap".as_ptr(),
            libc::MFD_CLOEXEC | libc::MFD_ALLOW_SEALING,
        )
    };
    if fd < 0 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: this File takes sole ownership of the descriptor returned above.
    let mut file = unsafe { std::fs::File::from_raw_fd(fd) };
    file.write_all(text.as_bytes())?;
    file.write_all(&[0])?;
    let seals = libc::F_SEAL_SHRINK | libc::F_SEAL_GROW | libc::F_SEAL_WRITE | libc::F_SEAL_SEAL;
    // SAFETY: fd is live and F_ADD_SEALS takes an integer mask.
    if unsafe { libc::fcntl(fd, libc::F_ADD_SEALS, seals) } < 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok((file, text.len() as u32 + 1))
}

struct Devices {
    link: Link,
    pointer: VirtualPointer,
    keyboard: Keyboard,
    started: Instant,
}

impl Devices {
    fn open(connection: Connection, deadline: Instant) -> Result<Self, DesktopError> {
        let failed = |failure| match failure {
            Failure::Late => {
                DesktopError::Unavailable("the compositor did not answer in time".into())
            }
            Failure::Lost(error) => DesktopError::Unavailable(error),
            Failure::Refused(error) => error,
        };
        let missing = |name: &str| DesktopError::Unavailable(format!("{name} is missing"));
        let mut link = Link::new(connection);
        let registry = link.discover(deadline).map_err(failed)?;
        let (pointer, version) = link
            .state
            .pointer
            .ok_or_else(|| missing("zwlr_virtual_pointer_manager_v1"))?;
        let keyboard = link
            .state
            .keyboard
            .ok_or_else(|| missing("zwp_virtual_keyboard_manager_v1"))?;
        let seat = link.state.seat.ok_or_else(|| missing("wl_seat"))?;
        let handle = link.queue.handle();
        let pointers: PointerManager = registry.bind(pointer, version.min(2), &handle, ());
        let manager: KeyboardManager = registry.bind(keyboard, 1, &handle, ());
        let seat: WlSeat = registry.bind(seat, 1, &handle, ());
        let base = create(&link, &manager, &seat, keymap::BASE).map_err(failed)?;
        let keyboard = Keyboard {
            manager,
            seat,
            base,
            text: None,
            symbols: Symbols::default(),
            held: Vec::new(),
        };
        let pointer = pointers.create_virtual_pointer(None, &handle, ());
        link.sync(deadline).map_err(failed)?;
        Ok(Self {
            link,
            pointer,
            keyboard,
            started: Instant::now(),
        })
    }

    fn send(&mut self, event: Notify) -> Result<(), Failure> {
        let deadline = Instant::now() + EVENT_LIMIT;
        let time = self.started.elapsed().as_millis() as u32;
        match event {
            Notify::Motion(x, y) => {
                let scaled = |v: f64| (v.clamp(0., 1.) * f64::from(EXTENT)).round() as u32;
                self.pointer
                    .motion_absolute(time, scaled(x), scaled(y), EXTENT, EXTENT);
            }
            Notify::Down(RemoteHeld::Button(button)) => {
                self.pointer
                    .button(time, code(button), ButtonState::Pressed);
            }
            Notify::Up(RemoteHeld::Button(button)) => {
                self.pointer
                    .button(time, code(button), ButtonState::Released);
            }
            Notify::Wheel(steps) => {
                let axis = Axis::VerticalScroll;
                let distance = WHEEL_STEP * f64::from(steps);
                self.pointer.axis_source(AxisSource::Wheel);
                self.pointer.axis(time, axis, distance);
                self.pointer.axis_discrete(time, axis, distance, steps);
            }
            Notify::Down(key) => {
                return self.keyboard.press(&mut self.link, key, time, deadline);
            }
            Notify::Up(key) => {
                return self.keyboard.release(&mut self.link, key, time, deadline);
            }
        }
        self.pointer.frame();
        self.link.sync(deadline)
    }
}

impl Drop for Devices {
    fn drop(&mut self) {
        if let Some(text) = &self.keyboard.text {
            text.destroy();
        }
        self.keyboard.base.destroy();
        self.pointer.destroy();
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
            .name("deskdive-input".into())
            .spawn(move || {
                // Connecting can block on a stalled compositor. The caller
                // stops waiting, and the closed channel ends this thread.
                let opened = connect().and_then(|c| Devices::open(c, Instant::now() + OPEN_LIMIT));
                let mut devices = match opened {
                    Ok(devices) => devices,
                    Err(error) => {
                        let _ = ready.send(Err(error));
                        return;
                    }
                };
                if ready.send(Ok(())).is_err() {
                    return;
                }
                while let Ok(Job { event, reply }) = queue.recv() {
                    let result = match devices.send(event) {
                        Ok(()) => Ok(()),
                        Err(Failure::Late) => Err(uncertain()),
                        Err(Failure::Refused(error)) => Err(error),
                        Err(Failure::Lost(error)) => {
                            tracing::warn!("Wayland input connection lost: {error}");
                            return;
                        }
                    };
                    let _ = reply.send(result);
                }
            })
            .map_err(|e| DesktopError::Backend(format!("cannot start input thread: {e}")))?;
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
        let (reply, answer) = oneshot::channel();
        let sent = self.jobs.send(Job { event, reply });
        async move {
            sent.ok()?;
            answer.await.ok()
        }
    }
}

/// Input that outlives capture epochs. The last clone releases every button
/// and key and closes the connection.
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
            .name("deskdive-input-queue".into())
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
            .map_err(|e| DesktopError::Backend(format!("cannot start input queue: {e}")))?;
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
            native: Some(Arc::new(self)),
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

/// Whether the compositor offers virtual pointers and virtual keyboards.
/// `None` if it did not answer.
pub(super) fn probe() -> Option<(bool, bool)> {
    let (result, answer) = mpsc::sync_channel(1);
    std::thread::spawn(move || {
        let found = Connection::connect_to_env().ok().and_then(|connection| {
            let deadline = Instant::now() + OPEN_LIMIT;
            let mut link = Link::new(connection);
            link.discover(deadline).ok()?;
            Some((link.state.pointer.is_some(), link.state.keyboard.is_some()))
        });
        let _ = result.send(found);
    });
    answer.recv_timeout(OPEN_LIMIT * 2).ok().flatten()
}

#[cfg(test)]
#[path = "../../../tests/fixtures/wayland_remote/wlr.rs"]
mod tests;
