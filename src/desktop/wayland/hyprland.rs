//! Read-only compositor metadata over Hyprland's request socket. It answers a
//! whole batch in one event-loop callback, so every value in a batch describes
//! the same state. No dispatchers, pointer movement or X11 state. `wlr` moves
//! the pointer and uses `cursor` to verify it.
use super::*;
use serde::{Deserialize, de::DeserializeOwned};
use std::io::{self, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::{ffi::OsStrExt, fs::FileTypeExt, fs::MetadataExt};
use std::path::Component;

/// Enough for a busy compositor while observing.
const OBSERVE_LIMIT: Duration = Duration::from_millis(500);
/// A press has 8 ms in total. A late answer is no evidence.
const CHECK_LIMIT: Duration = Duration::from_millis(5);
/// Text is checked before every character, and a new keymap can keep Hyprland
/// busy for a while. Ask again for up to 100 ms instead of cutting the text
/// short. This is safe, because only an answer within `CHECK_LIMIT` counts.
const TYPING_TRIES: usize = 20;
/// With one 40 ms pointer event, a verified move stays below 100 ms.
const CURSOR_LIMIT: Duration = Duration::from_millis(40);
const MAX_REPLY: usize = 1 << 20;
const SNAPSHOT: &str = "[[BATCH]]j/locked;j/activewindow;j/clients;j/layers;j/monitors;\
    j/getoption general:resize_on_border;j/getoption general:border_size;\
    j/getoption general:extend_border_grab_area";
const TOP: &str = "2";
const OVERLAY: &str = "3";

pub(super) struct Hyprland {
    socket: PathBuf,
    passthrough: Vec<String>,
    check_limit: Duration,
    /// Layout of the latest observation. A check must not queue behind the
    /// capture lock, which is held while `grim` runs.
    layout: Mutex<Vec<WaylandMonitor>>,
}

/// Several windows or a layer could take the input. The reply does not say
/// which one is on top.
#[derive(Debug, PartialEq)]
struct Unclear;

impl Hyprland {
    pub fn detect(passthrough: &[String]) -> Option<Self> {
        let signature = std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE")?;
        let mut parts = Path::new(&signature).components();
        let (Some(Component::Normal(instance)), None) = (parts.next(), parts.next()) else {
            return None;
        };
        let socket = PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR")?)
            .join("hypr")
            .join(instance)
            .join(".socket.sock");
        Some(Self::new(socket, passthrough))
    }

    pub fn new(socket: PathBuf, passthrough: &[String]) -> Self {
        Self {
            socket,
            passthrough: passthrough.to_vec(),
            check_limit: CHECK_LIMIT,
            layout: Mutex::default(),
        }
    }

    /// Native fallback for sessions without a usable xdg-output snapshot. Never
    /// mix a partial reply with another layout or infer a primary from focus.
    pub fn monitors(&self) -> Option<Vec<WaylandMonitor>> {
        let reply: Vec<Monitor> = self.query("j/monitors")?;
        let mut monitors = place_monitors(outputs(&reply)?).ok()?;
        for monitor in &mut monitors {
            monitor.info.primary = false;
        }
        Some(monitors)
    }

    /// Where the pointer is, in whole logical units.
    pub fn cursor(&self) -> Option<(i32, i32)> {
        let reply = self.request("j/cursorpos", CURSOR_LIMIT).ok()?;
        let Cursor { x, y } = serde_json::from_slice(&reply).ok()?;
        Some((x, y))
    }

    pub fn answers(&self) -> bool {
        self.snapshot(OBSERVE_LIMIT).is_some()
    }

    pub fn releases_keys_on_close(&self) -> Option<bool> {
        let request = "j/getoption input:virtualkeyboard:release_pressed_on_close";
        self.query::<Setting>(request)?.enabled()
    }

    /// Whether this socket and an xdg-output layout describe the same outputs.
    pub fn has_monitors(&self, layout: &[WaylandMonitor]) -> bool {
        self.query::<Vec<Monitor>>("j/monitors")
            .is_some_and(|live| same_outputs(&live, layout))
    }

    /// The compositor contradicted the observed layout since `observed`.
    pub fn layout_lost(&self) -> bool {
        self.layout.lock().unwrap().is_empty()
    }

    pub fn observed(&self, monitors: &[WaylandMonitor]) {
        let mut layout = self.layout.lock().unwrap();
        if *layout != monitors {
            *layout = monitors.to_vec();
        }
    }

    pub fn active_window(
        &self,
        monitors: &[WaylandMonitor],
    ) -> Option<(WindowInfo, WindowIdentity)> {
        self.query::<ActiveWindow>("j/activewindow")?
            .describe(monitors)
    }

    /// The window that would receive a click at this screenshot pixel.
    pub fn window_at(&self, point: (i32, i32)) -> Option<WindowIdentity> {
        let layout = self.layout.lock().unwrap().clone();
        let snapshot = self.snapshot(OBSERVE_LIMIT)?;
        if snapshot.locked.locked || !snapshot.matches(&layout) {
            return None;
        }
        snapshot
            .hit(logical_point(&layout, point)?, &self.passthrough)
            .ok()??
            .identity()
            .filter(proven)
    }

    /// `None` means the compositor gave no usable evidence.
    pub fn check(
        &self,
        target: &TargetBinding,
        meta: &ObservationMeta,
        binding: crate::surface::SurfaceBinding,
    ) -> Option<CheckResult> {
        use CheckResult::Changed;
        let pin = &target.evidence;
        pin.foreground.as_ref()?;
        let layout = self.layout.lock().unwrap().clone();
        if !layout.iter().map(|m| &m.info).eq(&meta.monitors) {
            return Some(Changed);
        }
        let mut late = 0;
        let snapshot = loop {
            match self.request(SNAPSHOT, self.check_limit) {
                Ok(reply) => break Snapshot::parse(&reply)?,
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
                    ) =>
                {
                    late += 1;
                    if target.anchor.is_some() || late == TYPING_TRIES {
                        return None;
                    }
                }
                Err(_) => return None,
            }
        };
        // Hyprland keeps reporting the last window while the screen is locked.
        if snapshot.locked.locked {
            return None;
        }
        if !snapshot.matches(&layout) {
            self.layout.lock().unwrap().clear();
            return Some(Changed);
        }
        let Some((window, foreground)) = snapshot.active.describe(&layout) else {
            return Some(Changed);
        };
        if !proven(&foreground) {
            return None;
        }
        let sample = target.anchor.map(|anchor| viewport::ResolvedPoint {
            anchor,
            region: None,
        });
        let hit = if let Some(anchor) = target.anchor {
            pin.hit.as_ref()?;
            if !meta.bounds.contains(anchor.0, anchor.1) {
                return Some(Changed);
            }
            let Some(point) = logical_point(&layout, anchor) else {
                return Some(Changed);
            };
            let Some(hit) = snapshot.hit(point, &self.passthrough).ok()? else {
                return Some(Changed);
            };
            Some(hit.identity().filter(proven)?)
        } else if snapshot.layer_may_have_keyboard(&self.passthrough) {
            return None;
        } else {
            None
        };
        let live = SurfaceEvidence {
            binding: binding.reference,
            topology_revision: pin.topology_revision,
            layout_revision: pin.layout_revision,
            source_revision: pin.source_revision,
            foreground: Some(foreground),
            geometry: window.bounds.map(|outer_bounds| WindowGeometry {
                outer_bounds,
                visible_frame_bounds: None,
            }),
            hit,
        };
        Some(target.check(binding.kind, None, &live, sample.as_ref()))
    }

    fn query<T: DeserializeOwned>(&self, request: &str) -> Option<T> {
        serde_json::from_slice(&self.request(request, OBSERVE_LIMIT).ok()?).ok()
    }

    fn snapshot(&self, limit: Duration) -> Option<Snapshot> {
        Snapshot::parse(&self.request(SNAPSHOT, limit).ok()?)
    }

    fn request(&self, request: &str, limit: Duration) -> io::Result<Vec<u8>> {
        let deadline = Instant::now() + limit;
        let left = || {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                Err(io::Error::from(io::ErrorKind::TimedOut))
            } else {
                Ok(Some(left))
            }
        };
        let socket = std::fs::symlink_metadata(&self.socket)?;
        // SAFETY: geteuid takes no arguments and has no preconditions.
        if !socket.file_type().is_socket() || socket.uid() != unsafe { libc::geteuid() } {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let mut stream = connect(&self.socket, left()?)?;
        stream.write_all(request.as_bytes())?;
        let mut reply = Vec::new();
        let mut chunk = [0; 16 * 1024];
        loop {
            stream.set_read_timeout(left()?)?;
            match stream.read(&mut chunk) {
                Ok(0) => {
                    left()?;
                    return Ok(reply);
                }
                Ok(n) if reply.len() + n <= MAX_REPLY => reply.extend_from_slice(&chunk[..n]),
                Ok(_) => return Err(io::ErrorKind::InvalidData.into()),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
    }
}

/// `UnixStream::connect` has no timeout and blocks once the queue of a hung
/// compositor is full. Linux applies the send timeout to connect as well.
fn connect(path: &Path, limit: Option<Duration>) -> io::Result<UnixStream> {
    // SAFETY: all-zero bytes are a valid sockaddr_un.
    let mut address: libc::sockaddr_un = unsafe { std::mem::zeroed() };
    address.sun_family = libc::AF_UNIX as libc::sa_family_t;
    let path = path.as_os_str().as_bytes();
    // Keep the terminating zero.
    if path.len() >= address.sun_path.len() || path.contains(&0) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    for (to, from) in address.sun_path.iter_mut().zip(path) {
        *to = *from as libc::c_char;
    }
    // SAFETY: socket takes no pointers. A nonnegative result is a new
    // descriptor that nothing else owns.
    let stream = unsafe {
        let fd = libc::socket(libc::AF_UNIX, libc::SOCK_STREAM | libc::SOCK_CLOEXEC, 0);
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        UnixStream::from(OwnedFd::from_raw_fd(fd))
    };
    stream.set_write_timeout(limit)?;
    // SAFETY: address is an initialized sockaddr_un of the given length and
    // outlives the call. The descriptor is open.
    let result = unsafe {
        libc::connect(
            stream.as_raw_fd(),
            (&raw const address).cast(),
            size_of_val(&address) as libc::socklen_t,
        )
    };
    if result < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(stream)
}

/// Undo `place_monitors` for the center of one screenshot pixel.
pub(super) fn logical_point(layout: &[WaylandMonitor], (x, y): (i32, i32)) -> Option<(f64, f64)> {
    let monitor = layout.iter().find(|m| m.info.bounds.contains(x, y))?;
    let (pixels, logical) = (monitor.info.bounds, monitor.logical);
    let axis = |v: i32, from: i32, size: u32, to: i32, len: u32| {
        f64::from(to) + (f64::from(v.abs_diff(from)) + 0.5) * f64::from(len) / f64::from(size)
    };
    Some((
        axis(x, pixels.x, pixels.width, logical.x, logical.width),
        axis(y, pixels.y, pixels.height, logical.y, logical.height),
    ))
}

/// The screenshot pixel at the center of one logical unit.
pub(super) fn pixel_at(layout: &[WaylandMonitor], (x, y): (i32, i32)) -> Option<(i32, i32)> {
    let monitor = layout.iter().find(|m| m.logical.contains(x, y))?;
    let (pixels, logical) = (monitor.info.bounds, monitor.logical);
    let axis = |v: i32, from: i32, size: u32, to: i32, len: u32| {
        let offset = (f64::from(v.abs_diff(from)) + 0.5) * f64::from(len) / f64::from(size);
        to.saturating_add(offset as i32)
    };
    Some((
        axis(x, logical.x, logical.width, pixels.x, pixels.width),
        axis(y, logical.y, logical.height, pixels.y, pixels.height),
    ))
}

/// An address can be reused. It names one window only with its lifetime.
fn proven(window: &WindowIdentity) -> bool {
    window.process_id.is_some() && window.lifetime.is_some()
}

fn identity(
    address: &str,
    class: Option<&str>,
    pid: Option<i64>,
    stable_id: Option<&str>,
) -> Option<WindowIdentity> {
    if u64::from_str_radix(address.strip_prefix("0x")?, 16).ok()? == 0 {
        return None;
    }
    let process_id = pid
        .and_then(|pid| u32::try_from(pid).ok())
        .filter(|p| *p != 0);
    let lifetime = stable_id
        .filter(|id| !id.trim().is_empty())
        .map(str::to_owned)
        .or_else(|| crate::desktop::preflight::process_start(process_id?));
    Some(WindowIdentity {
        id: address.to_owned(),
        app: class
            .filter(|name| !name.trim().is_empty())
            .map(str::to_owned),
        process_id,
        lifetime,
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Monitor {
    name: String,
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    scale: f64,
    transform: u8,
    disabled: Option<bool>,
    active_workspace: Option<Workspace>,
    special_workspace: Option<Workspace>,
    /// Left, top, right, bottom.
    reserved: Option<[f64; 4]>,
}

impl Monitor {
    fn output(&self) -> Option<LogicalOutput> {
        if self.name.trim().is_empty() || !self.scale.is_finite() || self.scale <= 0. {
            return None;
        }
        let native = match self.transform {
            0 | 2 | 4 | 6 => (self.width, self.height),
            1 | 3 | 5 | 7 => (self.height, self.width),
            _ => return None,
        };
        let logical = |n| (f64::from(n) / self.scale).round() as u32;
        Some(LogicalOutput {
            name: self.name.clone(),
            logical: Rect {
                x: self.x,
                y: self.y,
                width: logical(native.0),
                height: logical(native.1),
            },
            native,
            scale: self.scale,
        })
    }

    fn shows(&self, workspace: &Workspace) -> bool {
        self.active_workspace.as_ref() == Some(workspace) || self.special() == Some(workspace)
    }

    /// The scratchpad opened over the active workspace, if any.
    fn special(&self) -> Option<&Workspace> {
        self.special_workspace
            .as_ref()
            .filter(|w| !w.name.is_empty())
    }
}

fn outputs(monitors: &[Monitor]) -> Option<Vec<LogicalOutput>> {
    monitors
        .iter()
        .filter(|m| m.disabled != Some(true))
        .map(Monitor::output)
        .collect()
}

fn same_outputs(monitors: &[Monitor], layout: &[WaylandMonitor]) -> bool {
    let Some(live) = outputs(monitors) else {
        return false;
    };
    live.len() == layout.len()
        && live.iter().all(|o| {
            layout.iter().any(|m| {
                m.info.id == o.name
                    && m.logical == o.logical
                    && (m.info.bounds.width, m.info.bounds.height) == o.native
            })
        })
}

#[derive(Deserialize)]
struct Cursor {
    x: i32,
    y: i32,
}

/// Names can repeat after a rename. Compare every handle the version reports.
#[derive(Deserialize, PartialEq)]
struct Workspace {
    address: Option<String>,
    id: Option<i64>,
    name: String,
}

/// Older versions omit fields. Observation accepts that, a check does not.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ActiveWindow {
    /// Empty when no window has focus.
    #[serde(default)]
    address: String,
    #[serde(default)]
    title: String,
    class: Option<String>,
    mapped: Option<bool>,
    hidden: Option<bool>,
    at: Option<(i32, i32)>,
    size: Option<(u32, u32)>,
    pid: Option<i64>,
    stable_id: Option<String>,
}

impl ActiveWindow {
    fn describe(&self, monitors: &[WaylandMonitor]) -> Option<(WindowInfo, WindowIdentity)> {
        if self.mapped == Some(false) || self.hidden == Some(true) {
            return None;
        }
        let identity = identity(
            &self.address,
            self.class.as_deref(),
            self.pid,
            self.stable_id.as_deref(),
        )?;
        let bounds = self
            .at
            .zip(self.size)
            .and_then(|((x, y), (width, height))| {
                let region = Rect {
                    x,
                    y,
                    width,
                    height,
                };
                let mut matches = monitors
                    .iter()
                    .filter_map(|m| m.logical.project_region(region, m.info.bounds));
                let bounds = matches.next()?;
                matches.next().is_none().then_some(bounds)
            });
        let info = WindowInfo {
            id: self.address.clone(),
            title: self.title.clone(),
            app: identity.app.clone(),
            editable: None,
            bounds,
        };
        Some((info, identity))
    }
}

/// Every field that can rule a window out is required.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Client {
    address: String,
    mapped: bool,
    hidden: bool,
    visible: bool,
    accepts_input: bool,
    at: (i32, i32),
    size: (u32, u32),
    workspace: Workspace,
    floating: bool,
    pinned: bool,
    fullscreen: u8,
    class: String,
    pid: i64,
    stable_id: Option<String>,
}

impl Client {
    fn identity(&self) -> Option<WindowIdentity> {
        identity(
            &self.address,
            Some(&self.class),
            Some(self.pid),
            self.stable_id.as_deref(),
        )
    }

    fn contains(&self, point: (f64, f64), margin: f64) -> bool {
        let (x, y) = self.at;
        let (width, height) = self.size;
        Area {
            x: x.into(),
            y: y.into(),
            w: width.into(),
            h: height.into(),
        }
        .contains(point, margin)
    }

    fn floats(&self) -> bool {
        self.floating || self.pinned
    }
}

struct Area {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

impl Area {
    fn contains(&self, (x, y): (f64, f64), margin: f64) -> bool {
        x >= self.x - margin
            && y >= self.y - margin
            && x < self.x + self.w + margin
            && y < self.y + self.h + margin
    }
}

#[derive(Deserialize)]
struct Layer {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    namespace: String,
    pid: i64,
}

impl Layer {
    /// Our own layers never request the keyboard. See `overlay::wayland`.
    fn is_own(&self) -> bool {
        self.pid == i64::from(std::process::id()) && self.namespace.starts_with("deskdive-")
    }

    fn contains(&self, point: (f64, f64)) -> bool {
        let Self { x, y, w, h, .. } = *self;
        Area { x, y, w, h }.contains(point, 0.)
    }

    /// Bars reserve their strip, so windows stay clear of them.
    fn within_reserved(&self, monitor: &Monitor) -> Option<bool> {
        let [left, top, right, bottom] = monitor.reserved?;
        let area = monitor.output()?.logical;
        let (x, y) = (self.x - f64::from(area.x), self.y - f64::from(area.y));
        Some(
            x + self.w <= left
                || y + self.h <= top
                || x >= f64::from(area.width) - right
                || y >= f64::from(area.height) - bottom,
        )
    }
}

#[derive(Deserialize)]
struct Layers {
    levels: HashMap<String, Vec<Layer>>,
}

#[derive(Deserialize)]
struct Locked {
    locked: bool,
}

/// Switches were integers before they became booleans.
#[derive(Deserialize)]
struct Setting {
    #[serde(rename = "bool")]
    switch: Option<bool>,
    int: Option<u32>,
}

impl Setting {
    fn enabled(&self) -> Option<bool> {
        self.switch.or(self.int.map(|n| n != 0))
    }
}

struct Snapshot {
    locked: Locked,
    active: ActiveWindow,
    clients: Vec<Client>,
    layers: HashMap<String, Layers>,
    monitors: Vec<Monitor>,
    /// How far outside a window a click grabs its border instead of reaching
    /// the window behind it.
    border_grab: f64,
}

impl Snapshot {
    /// The reply is a sequence of JSON values in request order.
    fn parse(reply: &[u8]) -> Option<Self> {
        let mut values = serde_json::Deserializer::from_slice(reply);
        let mut snapshot = Self {
            locked: Deserialize::deserialize(&mut values).ok()?,
            active: Deserialize::deserialize(&mut values).ok()?,
            clients: Deserialize::deserialize(&mut values).ok()?,
            layers: Deserialize::deserialize(&mut values).ok()?,
            monitors: Deserialize::deserialize(&mut values).ok()?,
            border_grab: 0.,
        };
        let mut setting = || Setting::deserialize(&mut values).ok();
        let resize = setting()?;
        let (border, extra) = (setting()?.int?, setting()?.int?);
        if resize.enabled()? {
            snapshot.border_grab = f64::from(border) + f64::from(extra);
        }
        values.end().ok()?;
        Some(snapshot)
    }

    /// Whether the observed screenshot still maps onto these monitors.
    fn matches(&self, layout: &[WaylandMonitor]) -> bool {
        same_outputs(&self.monitors, layout)
    }

    /// Layers above windows. A missing monitor or level is no evidence.
    fn upper_layers(&self) -> Option<Vec<(&Monitor, &Layer)>> {
        let mut layers = Vec::new();
        for monitor in self.monitors.iter().filter(|m| m.disabled != Some(true)) {
            let levels = &self.layers.get(&monitor.name)?.levels;
            for level in [TOP, OVERLAY] {
                layers.extend(levels.get(level)?.iter().map(|layer| (monitor, layer)));
            }
        }
        Some(layers)
    }

    /// A launcher can hold the keyboard while `activewindow` still names the
    /// window behind it. The reply does not say who has the keyboard, so only
    /// bars, our HUD and configured layers are assumed not to.
    fn layer_may_have_keyboard(&self, passthrough: &[String]) -> bool {
        self.upper_layers().is_none_or(|layers| {
            layers.iter().any(|(monitor, layer)| {
                !layer.is_own()
                    && !passthrough.contains(&layer.namespace)
                    && layer.within_reserved(monitor) != Some(true)
            })
        })
    }

    /// Follows Hyprland's own hit test where the reply is conclusive. The
    /// client list has no documented stacking order, so never infer one.
    fn hit(&self, point: (f64, f64), passthrough: &[String]) -> Result<Option<&Client>, Unclear> {
        let mut under = self.monitors.iter().filter(|m| {
            m.disabled != Some(true)
                && m.output().is_some_and(|o| {
                    let Rect {
                        x,
                        y,
                        width,
                        height,
                    } = o.logical;
                    Area {
                        x: x.into(),
                        y: y.into(),
                        w: width.into(),
                        h: height.into(),
                    }
                    .contains(point, 0.)
                })
        });
        let (Some(monitor), None) = (under.next(), under.next()) else {
            return Err(Unclear);
        };
        // Input regions are not reported. Only our Canvas is known to have none.
        // It spans every monitor whenever the HUD is visible.
        if self.upper_layers().ok_or(Unclear)?.iter().any(|(_, l)| {
            l.contains(point)
                && !passthrough.contains(&l.namespace)
                && !(l.is_own() && l.namespace == "deskdive-canvas")
        }) {
            return Err(Unclear);
        }
        if monitor.active_workspace.is_none() {
            return Err(Unclear);
        }
        // `visible` stays true on a workspace that is not shown. Floating
        // windows can reach over from another monitor, tiled ones cannot.
        let shown = |c: &&Client| {
            c.mapped
                && !c.hidden
                && c.accepts_input
                && if c.floats() {
                    c.pinned || self.monitors.iter().any(|m| m.shows(&c.workspace))
                } else {
                    monitor.shows(&c.workspace)
                }
        };
        // Positions are truncated to whole units, so a neighbour can start
        // just before its reported edge.
        let mut found: Vec<_> = self
            .clients
            .iter()
            .filter(shown)
            .filter(|c| {
                let grab = if c.floats() { self.border_grab } else { 0. };
                c.contains(point, 1. + grab)
            })
            .collect();
        if let Some(special) = monitor.special() {
            // Whether a miss falls through to the workspace below is a setting.
            if !found.iter().any(|c| c.workspace == *special) {
                return Err(Unclear);
            }
            found.retain(|c| c.pinned || Some(&c.workspace) != monitor.active_workspace.as_ref());
        }
        if self
            .clients
            .iter()
            .filter(shown)
            .any(|c| c.fullscreen != 0 && monitor.shows(&c.workspace))
            && !matches!(found[..], [only] if only.fullscreen != 0)
        {
            return Err(Unclear);
        }
        if found.iter().any(|c| c.floats()) {
            found.retain(|c| c.floats());
        }
        match found[..] {
            [] => Ok(None),
            // A transparent window still takes input, but nobody can aim at it.
            [only] if only.visible && only.contains(point, 0.) => Ok(Some(only)),
            _ => Err(Unclear),
        }
    }
}

#[cfg(test)]
pub(super) mod tests;
