use std::collections::HashMap;
use std::ffi::CString;
use std::fs::{self, File};
use std::io::{self, Read};
use std::os::fd::{AsRawFd, FromRawFd, RawFd};
use std::os::unix::fs::{DirEntryExt, FileTypeExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use crate::desktop::{
    DesktopError, InputEvent, InputKind, InputSource, InterventionSource, MouseButton,
};
use futures::stream::{self, BoxStream, SelectAll, StreamExt};
use tokio::io::{Interest, unix::AsyncFd};
use tokio::time::Instant;

fn open_read_only(path: &Path) -> io::Result<File> {
    File::options()
        .read(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC | libc::O_NOFOLLOW)
        .open(path)
}

fn source(input: &Path, bus: &str, name: &str) -> Option<InterventionSource> {
    // uinput can copy a USB name, phys and bus ID. Require a matching kernel
    // transport in the canonical device ancestry, independent of those claims.
    let path = input.strip_prefix("/sys/devices").ok()?.to_str()?;
    let name = name.trim().to_ascii_lowercase();
    let echoes = [
        "virtual",
        "uinput",
        "synthetic",
        "echo",
        "loopback",
        "deskdive",
    ];
    if name.is_empty() || echoes.iter().any(|marker| name.contains(marker)) {
        return None;
    }
    let mut physical = false;
    for part in path.split('/') {
        if ["virtual", "virtio", "vhci_hcd", "dummy_hcd"]
            .iter()
            .any(|p| part.starts_with(p))
        {
            return None;
        }
        let numbered = |prefix: &str| {
            part.strip_prefix(prefix)
                .is_some_and(|id| id.parse::<u32>().is_ok())
        };
        physical |= match bus.trim() {
            "0003" => numbered("usb"),
            "0005" => part == "bluetooth",
            "0011" => part == "i8042",
            "0018" => numbered("i2c-"),
            "001c" => numbered("spi"),
            _ => return None,
        };
    }
    physical.then_some(InterventionSource::Evdev)
}

// Sysfs prints native unsigned longs most significant word first.
struct Bitmap {
    words: Vec<u64>,
    width: u32,
}

impl Bitmap {
    fn parse(text: &str, width: u32) -> io::Result<Self> {
        let invalid = || io::Error::new(io::ErrorKind::InvalidData, "invalid evdev bitmap");
        let mut words = Vec::new();
        for word in text.split_whitespace().rev() {
            if word.len() > (width / 4) as usize || !word.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err(invalid());
            }
            words.push(u64::from_str_radix(word, 16).map_err(|_| invalid())?);
        }
        if words.is_empty() {
            return Err(invalid());
        }
        Ok(Self { words, width })
    }

    fn has(&self, bit: u32) -> bool {
        self.words
            .get((bit / self.width) as usize)
            .is_some_and(|word| word & (1 << (bit % self.width)) != 0)
    }
}

// linux/input-event-codes.h
const EV_SYN: u16 = 0;
const EV_KEY: u16 = 1;
const EV_REL: u16 = 2;
const EV_ABS: u16 = 3;
const SYN_REPORT: u16 = 0;
const SYN_DROPPED: u16 = 3;
const KEY_ESC: u16 = 1;
const BTN_LEFT: u16 = 0x110;
const BTN_RIGHT: u16 = 0x111;
const BTN_MIDDLE: u16 = 0x112;
const BTN_TOOL_FINGER: u16 = 0x145;
const BTN_TOOL_QUINTTAP: u16 = 0x148;
const BTN_TOUCH: u16 = 0x14a;
const BTN_TOOL_DOUBLETAP: u16 = 0x14d;
const BTN_TOOL_QUADTAP: u16 = 0x14f;
const ABS_X: u16 = 0;
const ABS_Y: u16 = 1;
const INPUT_PROP_DIRECT: u32 = 1;
const INPUT_PROP_BUTTONPAD: u32 = 2;

fn clickpad(events: &Bitmap, keys: &Bitmap, properties: &Bitmap) -> bool {
    events.has(EV_KEY.into())
        && events.has(EV_ABS.into())
        && keys.has(BTN_TOUCH.into())
        && keys.has(BTN_LEFT.into())
        && (keys.has(BTN_TOOL_FINGER.into()) || properties.has(INPUT_PROP_BUTTONPAD))
        && !properties.has(INPUT_PROP_DIRECT)
}

/// Finger travel and taps of one clickpad, from the single-touch axes. Travel
/// becomes ordinary motion, so the takeover deadband stays the only threshold.
struct Touch {
    /// Motion units per device unit for X and Y, at 1000 units per inch.
    scale: [f64; 2],
    position: [i32; 2],
    reported: [i32; 2],
    down: bool,
    /// Bit n is set while the kernel reports n + 1 fingers.
    tools: u8,
    fingers: u32,
    contact: Option<Contact>,
    buttons: u8,
    clicked: bool,
    /// Second half of a tap, delivered before the next read.
    release: Option<Sample>,
}

/// From the first finger down to the last finger up.
struct Contact {
    /// When the last finger landed, or lifted after that in time for a tap.
    since: Duration,
    /// Fingers of a possible tap, 0 after a hold.
    armed: u32,
    moved: (f64, f64),
    /// Travel or a physical click. No later finger can make this a tap.
    dead: bool,
}

const UNITS_PER_MM: f64 = 1000. / 25.4;
const TAP_TIME: Duration = Duration::from_millis(180);
const TAP_TRAVEL: f64 = 1.3 * UNITS_PER_MM;

impl Touch {
    /// `None` without a usable resolution. The pad then reports only buttons.
    fn new(axes: [libc::input_absinfo; 2]) -> Option<Self> {
        if axes
            .iter()
            .any(|a| a.resolution <= 0 || a.maximum <= a.minimum)
        {
            return None;
        }
        let position = axes.map(|a| a.value);
        Some(Self {
            scale: axes.map(|a| UNITS_PER_MM / f64::from(a.resolution)),
            position,
            reported: position,
            // A finger may already rest on the pad, and its touch edge is gone.
            // Without one, no axis event arrives before the next touch edge.
            down: true,
            tools: 0,
            fingers: 1,
            contact: Some(Contact {
                since: Duration::ZERO,
                armed: 0,
                moved: (0., 0.),
                dead: true,
            }),
            buttons: 0,
            clicked: false,
            release: None,
        })
    }

    fn record(&mut self, ty: u16, code: u16, value: i32) {
        let set = |mask: &mut u8, bit: u16| {
            *mask = *mask & !(1 << bit) | u8::from(value != 0) << bit;
        };
        match (ty, code) {
            (EV_ABS, ABS_X | ABS_Y) => self.position[usize::from(code)] = value,
            (EV_KEY, BTN_TOUCH) => {
                self.down = value != 0;
                if self.down {
                    self.contact = None;
                }
            }
            (EV_KEY, BTN_TOOL_FINGER) => set(&mut self.tools, 0),
            (EV_KEY, BTN_TOOL_DOUBLETAP..=BTN_TOOL_QUADTAP) => {
                set(&mut self.tools, code - BTN_TOOL_DOUBLETAP + 1);
            }
            (EV_KEY, BTN_TOOL_QUINTTAP) => set(&mut self.tools, 4),
            (EV_KEY, BTN_LEFT..=BTN_MIDDLE) => {
                set(&mut self.buttons, code - BTN_LEFT);
                self.clicked |= value != 0;
            }
            _ => {}
        }
    }

    /// One complete frame. The kernel moves the single-touch axes to another
    /// finger when one lifts, so a changed finger count only sets a new origin.
    fn report(&mut self, time: Duration) -> Option<Gesture> {
        let fingers = match self.down {
            true => (u8::BITS - self.tools.leading_zeros()).max(1),
            false => 0,
        };
        let before = std::mem::replace(&mut self.fingers, fingers);
        let from = std::mem::replace(&mut self.reported, self.position);
        let clicked = self.clicked;
        if fingers == 0 {
            self.clicked = self.buttons != 0;
        }
        let Some(contact) = &mut self.contact else {
            if fingers > 0 {
                self.contact = Some(Contact {
                    since: time,
                    armed: fingers,
                    moved: (0., 0.),
                    dead: false,
                });
            }
            return None;
        };
        contact.dead |= clicked;
        if fingers > before {
            contact.since = time;
            contact.armed = fingers;
            return None;
        }
        if fingers < before {
            // Like libinput, restart the time limit with every finger. Three
            // fingers click once the first one lifts, two need both to lift.
            let in_time = time.saturating_sub(contact.since) <= TAP_TIME;
            contact.since = time;
            let armed = if in_time { contact.armed } else { 0 };
            let tap = match armed {
                1 if fingers == 0 => Some(BTN_LEFT),
                2 if fingers == 0 => Some(BTN_RIGHT),
                3 => Some(BTN_MIDDLE),
                _ => None,
            };
            contact.armed = if tap.is_some() { 0 } else { armed };
            let dead = contact.dead;
            if fingers == 0 {
                self.contact = None;
            }
            return tap.filter(|_| !dead).map(Gesture::Tap);
        }
        if fingers == 0 || from == self.position {
            return None;
        }
        let delta = |i: usize| (f64::from(self.position[i]) - f64::from(from[i])) * self.scale[i];
        let (dx, dy) = (delta(0), delta(1));
        contact.moved.0 += dx;
        contact.moved.1 += dy;
        contact.dead |= contact.moved.0.hypot(contact.moved.1) >= TAP_TRAVEL;
        Some(Gesture::Motion { dx, dy })
    }
}

enum Gesture {
    Motion { dx: f64, dy: f64 },
    Tap(u16),
}

fn abs_info(file: &File, axis: u16) -> io::Result<libc::input_absinfo> {
    // SAFETY: input_absinfo is plain integers, so all zeroes is valid.
    let mut info: libc::input_absinfo = unsafe { std::mem::zeroed() };
    let request = libc::_IOR::<libc::input_absinfo>(b'E'.into(), 0x40 + u32::from(axis));
    // SAFETY: the fd is live and EVIOCGABS writes at most this one struct.
    if unsafe { libc::ioctl(file.as_raw_fd(), request, &mut info) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(info)
}

struct Device {
    file: File,
    group: String,
    escape: bool,
    buttons_only: bool,
    touch: Option<Touch>,
}

fn evdev(path: &Path) -> io::Result<Option<Device>> {
    let node = path.symlink_metadata()?;
    if !node.file_type().is_char_device() || libc::major(node.rdev()) != 13 {
        return Ok(None);
    }
    let sys = fs::canonicalize(format!("/sys/dev/char/13:{}", libc::minor(node.rdev())))?;
    if sys.file_name() != path.file_name() {
        return Ok(None);
    }
    let input = sys
        .parent()
        .ok_or_else(|| io::Error::other("missing evdev parent"))?;
    let attr = |name| fs::read_to_string(input.join(name));
    if source(input, &attr("id/bustype")?, &attr("name")?).is_none() {
        return Ok(None);
    }
    let bitmap = |name| Bitmap::parse(&attr(name)?, libc::c_ulong::BITS);
    let keys = bitmap("capabilities/key")?;
    let escape = keys.has(KEY_ESC.into());
    // Preserve relative motion and wheels on composite interfaces. Only an
    // otherwise ineligible node needs proof of a physical clickpad.
    let buttons_only = !escape && {
        let rel = bitmap("capabilities/rel")?;
        ![0, 1, 6, 8].into_iter().any(|axis| rel.has(axis))
    };
    if buttons_only && !clickpad(&bitmap("capabilities/ev")?, &keys, &bitmap("properties")?) {
        return Ok(None);
    }
    // Composite HID interfaces share a physical port but differ in /inputN.
    let phys = attr("phys")?;
    let group = phys.trim().split("/input").next().unwrap();
    if group.is_empty() {
        return Ok(None);
    }
    let file = open_read_only(path)?;
    let opened = file.metadata()?;
    if opened.ino() != node.ino() || opened.rdev() != node.rdev() {
        return Err(io::Error::other("evdev node replaced during open"));
    }
    // EVIOCSCLOCKID changes only this reader's timestamp clock. No grab or
    // device state change. Never mix the default realtime clock into intervals.
    let request = libc::_IOW::<libc::c_int>(b'E'.into(), 0xa0);
    // SAFETY: the fd is live and the pointer addresses the required clock ID.
    if unsafe { libc::ioctl(file.as_raw_fd(), request, &libc::CLOCK_MONOTONIC) } < 0 {
        return Err(io::Error::last_os_error());
    }
    // Only a node that passed `clickpad` is buttons_only.
    let touch = match (abs_info(&file, ABS_X), abs_info(&file, ABS_Y)) {
        (Ok(x), Ok(y)) if buttons_only => Touch::new([x, y]),
        _ => None,
    };
    Ok(Some(Device {
        file,
        group: group.to_owned(),
        escape,
        buttons_only,
        touch,
    }))
}

struct Sample {
    time: Duration,
    code: u16,
    event: InputEvent,
}

/// One state per physical device. A release re-arms the key immediately,
/// even when the next press falls in the very same millisecond.
#[derive(Default)]
struct Dedup {
    edges: HashMap<u16, (Duration, bool)>,
    axes: HashMap<u16, (Duration, RawFd, InputKind)>,
}

impl Dedup {
    fn accept(&mut self, feed: RawFd, sample: Sample) -> Option<InputEvent> {
        let Sample { time, code, event } = sample;
        match &event.kind {
            InputKind::Button { pressed, .. } | InputKind::Key { pressed, .. } => {
                if let Some((last, down)) = self.edges.get(&code)
                    && (time < *last || down == pressed)
                {
                    return None;
                }
                self.edges.insert(code, (time, *pressed));
            }
            kind => {
                if let Some((last, other, previous)) = self.axes.get(&code)
                    && time == *last
                    && feed != *other
                    && kind == previous
                {
                    return None;
                }
                self.axes.insert(code, (time, feed, kind.clone()));
            }
        }
        Some(event)
    }
}

fn button(code: u16, pressed: bool) -> InputKind {
    InputKind::Button {
        button: match code {
            BTN_LEFT => MouseButton::Left,
            BTN_RIGHT => MouseButton::Right,
            _ => MouseButton::Middle,
        },
        pressed,
        on_overlay: false,
    }
}

fn read_sample(
    mut reader: impl Read,
    buttons_only: bool,
    motion: &mut (f64, f64),
    touch: Option<&mut Touch>,
) -> io::Result<Option<Sample>> {
    let mut bytes = [0; size_of::<libc::input_event>()];
    if reader.read(&mut bytes)? != bytes.len() {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "incomplete evdev record",
        ));
    }
    // Takeover uses local receipt time. Only inter-event gaps use the kernel clock.
    let at = Instant::now();
    // Linux input_event uses two native words even on 32-bit time64 systems.
    const WORD: usize = size_of::<libc::c_long>();
    let (clock, fields) = bytes.split_at(2 * WORD);
    let sec = libc::c_long::from_ne_bytes(clock[..WORD].try_into().unwrap());
    let usec = libc::c_long::from_ne_bytes(clock[WORD..].try_into().unwrap());
    let ty = u16::from_ne_bytes(fields[..2].try_into().unwrap());
    let code = u16::from_ne_bytes(fields[2..4].try_into().unwrap());
    let value = i32::from_ne_bytes(fields[4..].try_into().unwrap());
    if sec < 0 || !(0..1_000_000).contains(&usec) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid evdev timestamp",
        ));
    }
    let time = Duration::new(sec as u64, usec as u32 * 1000);
    let sample = |code, kind| Sample {
        time,
        code,
        event: InputEvent {
            source: InputSource::Physical,
            at,
            server_time_ms: Some(time.as_millis() as u32),
            kind,
        },
    };
    if let Some(touch) = touch {
        touch.record(ty, code, value);
        if (ty, code) == (EV_SYN, SYN_REPORT) {
            return Ok(touch.report(time).map(|gesture| match gesture {
                Gesture::Motion { dx, dy } => sample(code, InputKind::Motion { dx, dy }),
                Gesture::Tap(code) => {
                    touch.release = Some(sample(code, button(code, false)));
                    sample(code, button(code, true))
                }
            }));
        }
    }
    // linux/input-event-codes.h. Never pass through typed text or a trusted hit.
    let kind = match (ty, code, value) {
        (EV_SYN, SYN_DROPPED, _) => return Err(io::Error::other("evdev SYN_DROPPED")),
        (EV_KEY, _, 2) => return Ok(None), // kernel autorepeat
        (EV_KEY, BTN_LEFT..=BTN_MIDDLE, 0 | 1) => button(code, value == 1),
        _ if buttons_only => return Ok(None),
        // Composite interfaces can also emit BTN_TOUCH and BTN_TOOL_*.
        (EV_KEY, BTN_TOUCH | 0x140..=0x148 | 0x14d..=0x14f, _) => return Ok(None),
        (EV_KEY, _, 0 | 1) => InputKind::Key {
            key: match code {
                KEY_ESC => "Escape",
                66 => "F8",
                _ => "Key",
            }
            .into(),
            pressed: value == 1,
        },
        (EV_REL, _, 0) => return Ok(None),
        (EV_REL, 0, dx) => {
            motion.0 += f64::from(dx);
            return Ok(None);
        }
        (EV_REL, 1, dy) => {
            motion.1 += f64::from(dy);
            return Ok(None);
        }
        (EV_SYN, SYN_REPORT, _) if *motion != (0., 0.) => {
            // SYN_REPORT timestamps the complete vector for mirrored-feed deduplication.
            let (dx, dy) = std::mem::take(motion);
            InputKind::Motion { dx, dy }
        }
        (EV_REL, 6 | 8, delta) => InputKind::Scroll { delta },
        _ => return Ok(None),
    };
    Ok(Some(sample(code, kind)))
}

fn register(file: File) -> io::Result<AsyncFd<File>> {
    // SAFETY: AsyncFd exclusively owns this File for its entire registration.
    Ok(unsafe { AsyncFd::register_with_interest(file, Interest::READABLE) }?)
}

fn watch(dir: &Path) -> io::Result<AsyncFd<File>> {
    let path = CString::new(dir.as_os_str().as_encoded_bytes())?;
    // SAFETY: inotify_init1 returns a new fd on success.
    let fd = unsafe { libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: this is the sole owner of the successful result above.
    let file = unsafe { File::from_raw_fd(fd) };
    let mask = libc::IN_CREATE
        | libc::IN_DELETE
        | libc::IN_MOVED_FROM
        | libc::IN_MOVED_TO
        | libc::IN_DELETE_SELF
        | libc::IN_MOVE_SELF;
    // SAFETY: path is NUL-terminated and file keeps fd open.
    if unsafe { libc::inotify_add_watch(fd, path.as_ptr(), mask) } < 0 {
        return Err(io::Error::last_os_error());
    }
    register(file)
}

fn changed(mut file: &File) -> io::Result<()> {
    let mut buf = [0; 4096];
    let n = file.read(&mut buf)?;
    let mut data = &buf[..n];
    while let Some((header, rest)) =
        data.split_first_chunk::<{ size_of::<libc::inotify_event>() }>()
    {
        // SAFETY: one complete header of integer fields, possibly unaligned.
        let notice = unsafe {
            header
                .as_ptr()
                .cast::<libc::inotify_event>()
                .read_unaligned()
        };
        if notice.mask
            & (libc::IN_IGNORED | libc::IN_Q_OVERFLOW | libc::IN_DELETE_SELF | libc::IN_MOVE_SELF)
            != 0
        {
            return Err(io::Error::other("evdev directory watch lost"));
        }
        data = rest
            .get(notice.len as usize..)
            .ok_or_else(|| io::Error::other("short inotify record"))?;
    }
    if n == 0 || !data.is_empty() {
        return Err(io::Error::other("incomplete evdev directory notification"));
    }
    Ok(())
}

type OpenDevice = fn(&Path) -> io::Result<Option<Device>>;
type Feed = BoxStream<'static, io::Result<(Arc<str>, RawFd, Option<Sample>)>>;

struct Monitor {
    dir: PathBuf,
    watch: AsyncFd<File>,
    open: OpenDevice,
    active: HashMap<PathBuf, u64>,
    feeds: SelectAll<Feed>,
    groups: HashMap<Arc<str>, Dedup>,
}

fn event_nodes(dir: &Path) -> io::Result<HashMap<PathBuf, u64>> {
    let mut nodes = HashMap::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name();
        if let Some(id) = name.as_encoded_bytes().strip_prefix(b"event")
            && !id.is_empty()
            && id.iter().all(u8::is_ascii_digit)
        {
            nodes.insert(entry.path(), entry.ino());
        }
    }
    Ok(nodes)
}

#[allow(dead_code)] // Included directly by tests/native_linux_suite.rs.
fn probe_in(dir: &Path, open: OpenDevice) -> io::Result<usize> {
    let mut count = 0usize;
    let mut has_escape = false;
    for path in event_nodes(dir)?.into_keys() {
        let Some(device) = open(&path)? else {
            continue;
        };
        count += 1;
        has_escape |= device.escape;
    }
    if !has_escape {
        return Err(io::Error::other("no verified evdev Escape key"));
    }
    Ok(count)
}

#[allow(dead_code)] // Included directly by tests/native_linux_suite.rs.
pub(super) fn probe() -> io::Result<usize> {
    probe_in(Path::new("/dev/input"), evdev)
}

impl Monitor {
    fn start(dir: &Path, open: OpenDevice) -> io::Result<Self> {
        let mut monitor = Self {
            dir: dir.into(),
            watch: watch(dir)?, // arm before the first snapshot
            open,
            active: HashMap::new(),
            feeds: SelectAll::new(),
            groups: HashMap::new(),
        };
        monitor.scan()?;
        Ok(monitor)
    }

    fn scan(&mut self) -> io::Result<()> {
        let nodes = event_nodes(&self.dir)?;
        // Even replacement at the same path requires new proof and resume.
        if self
            .active
            .iter()
            .any(|(path, ino)| nodes.get(path) != Some(ino))
        {
            return Err(io::Error::other("monitored evdev device removed"));
        }
        // Once the first scan succeeds, removing any feed is fatal above.
        let mut has_escape = !self.active.is_empty();
        for (path, ino) in nodes {
            if self.active.contains_key(&path) {
                continue;
            }
            let Some(device) = (self.open)(&path)? else {
                continue;
            };
            let file = register(device.file)?;
            let group = Arc::<str>::from(device.group);
            let buttons_only = device.buttons_only;
            has_escape |= device.escape;
            self.active.insert(path, ino);
            self.feeds.push(
                stream::try_unfold(
                    (file, group, (0., 0.), device.touch),
                    move |(file, group, mut motion, mut touch)| async move {
                        let release = touch.as_mut().and_then(|touch| touch.release.take());
                        let sample = match release {
                            Some(release) => Some(release),
                            None => {
                                file.async_io(Interest::READABLE, |f| {
                                    read_sample(f, buttons_only, &mut motion, touch.as_mut())
                                })
                                .await?
                            }
                        };
                        let item = (group.clone(), file.as_raw_fd(), sample);
                        Ok(Some((item, (file, group, motion, touch))))
                    },
                )
                .boxed(),
            );
        }
        if !has_escape {
            return Err(io::Error::other("no verified evdev Escape key"));
        }
        Ok(())
    }

    async fn next(&mut self) -> io::Result<InputEvent> {
        loop {
            tokio::select! {
                biased;
                result = self.watch.async_io(Interest::READABLE, changed) => {
                    result?;
                    self.scan()?;
                }
                item = self.feeds.next() => {
                    let (group, fd, sample) = item.ok_or_else(|| io::Error::other("evdev streams ended"))??;
                    if let Some(sample) = sample
                        && let Some(event) = self.groups.entry(group).or_default().accept(fd, sample)
                    {
                        return Ok(event);
                    }
                }
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum MonitorHealth {
    Disabled,
    Starting,
    Live,
    Lost,
}

type Health = tokio::sync::watch::Sender<MonitorHealth>;
type Events = BoxStream<'static, Result<InputEvent, DesktopError>>;

struct Live(Health);

impl Drop for Live {
    fn drop(&mut self) {
        self.0.send_replace(MonitorHealth::Lost);
    }
}

pub(super) fn monitored(health: &Health) -> Events {
    if *health.borrow() == MonitorHealth::Disabled {
        return stream::pending().boxed();
    }
    monitor_in(Path::new("/dev/input"), evdev, health.clone())
}

fn monitor_in(dir: &Path, open: OpenDevice, health: Health) -> Events {
    health.send_replace(MonitorHealth::Starting);
    let live = Live(health);
    let monitor = match Monitor::start(dir, open) {
        Ok(monitor) => monitor,
        Err(error) => {
            return stream::once(async move {
                Err(DesktopError::Unavailable(format!("Wayland evdev: {error}")))
            })
            .boxed();
        }
    };
    live.0.send_replace(MonitorHealth::Live);
    // The first loss is terminal. Drop all fds before delivering the error so
    // the owner can revoke and release without a silent reconnect.
    stream::try_unfold((monitor, live), |(mut monitor, live)| async move {
        let event = monitor
            .next()
            .await
            .map_err(|e| DesktopError::Backend(format!("Wayland evdev: {e}")))?;
        Ok(Some((event, (monitor, live))))
    })
    .boxed()
}

// tests/native_linux_suite.rs also exercises the device stream in isolation.
#[cfg(test)]
fn monitor(dir: &Path, open: OpenDevice) -> Events {
    monitor_in(
        dir,
        open,
        tokio::sync::watch::channel(MonitorHealth::Starting).0,
    )
}

#[cfg(test)]
tokio::task_local! {
    pub(super) static WAYLAND_MONITOR: bool;
}

#[cfg(test)]
fn when_enabled(start: impl FnOnce() -> Events) -> Events {
    if WAYLAND_MONITOR
        .try_with(|enabled| *enabled)
        .unwrap_or(false)
    {
        start()
    } else {
        stream::once(async { Err(DesktopError::Unavailable("Wayland monitor disabled".into())) })
            .boxed()
    }
}

#[cfg(test)]
#[allow(dead_code)] // Used by tests/native_linux_suite.rs.
pub(super) fn events() -> BoxStream<'static, Result<InputEvent, DesktopError>> {
    when_enabled(|| monitor(Path::new("/dev/input"), evdev))
}

#[cfg(test)]
mod health_tests {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/wayland_remote/health.rs"
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read_event(reader: impl Read) -> io::Result<Option<Sample>> {
        read_sample(reader, false, &mut (0., 0.), None)
    }

    pub(super) fn record(us: u64, ty: u16, code: u16, value: i32) -> Vec<u8> {
        let mut bytes = ((us / 1_000_000) as libc::c_long).to_ne_bytes().to_vec();
        bytes.extend(((us % 1_000_000) as libc::c_long).to_ne_bytes());
        bytes.extend(ty.to_ne_bytes());
        bytes.extend(code.to_ne_bytes());
        bytes.extend(value.to_ne_bytes());
        bytes
    }

    #[test]
    fn disabled_never_starts_directory_or_fd_io() {
        for enabled in [false, true] {
            let mut started = false;
            let _stream = WAYLAND_MONITOR.sync_scope(enabled, || {
                when_enabled(|| {
                    started = true;
                    stream::empty().boxed()
                })
            });
            assert_eq!(started, enabled);
        }
        drop(when_enabled(|| {
            panic!("the opt-in leaked out of its scope")
        }));
    }

    #[test]
    fn sysfs_bitmaps_follow_the_abi_and_reject_invalid_words() {
        for (width, raw) in [
            (32, "420 0 10000 0 0 0 0 0 0 0 2\n"),
            (64, "420\t10000 0 0 0 2\n"),
        ] {
            let keys = Bitmap::parse(raw, width).unwrap();
            for bit in [1, 0x110, 0x145, 0x14a] {
                assert!(keys.has(bit));
            }
            for bit in [0, 0x111, 0x146, 0x300] {
                assert!(!keys.has(bit));
            }
            for bad in ["", "  ", "xyz 2", "1 +2", "2 0x1", "10000000000000000"] {
                assert!(Bitmap::parse(bad, width).is_err());
            }
        }
        assert!(Bitmap::parse("100000000 2", 32).is_err());
        assert!(Bitmap::parse("100000000 2", 64).unwrap().has(96));
    }

    #[test]
    fn absolute_buttons_require_a_non_direct_clickpad() {
        let pad = |ev, keys, props| {
            let map = |s| Bitmap::parse(s, 64).unwrap();
            clickpad(&map(ev), &map(keys), &map(props))
        };
        let finger = "420 10000 0 0 0 0";
        let touch = "400 10000 0 0 0 0";
        assert!(pad("b", finger, "0"));
        assert!(pad("b", touch, "4"));
        assert!(!pad("b", finger, "6")); // direct input
        assert!(!pad("9", finger, "4")); // no EV_KEY
        assert!(!pad("3", finger, "4")); // no EV_ABS
        assert!(!pad("b", touch, "0"));
        assert!(!pad("b", "20 10000 0 0 0 0", "4")); // no touch
        assert!(!pad("b", "420 0 0 0 0 0", "4")); // no left button
    }

    #[test]
    fn physical_bus_and_sysfs_ancestry_must_agree_even_for_usb_named_echoes() {
        let usb = Path::new("/sys/devices/pci0000:00/usb1/1-2/1-2:1.0/input/input9");
        assert_eq!(
            source(usb, "0003", "USB Keyboard"),
            Some(InterventionSource::Evdev)
        );
        assert_eq!(source(usb, "0006", "USB Keyboard"), None);
        assert_eq!(source(usb, "", "USB Keyboard"), None);
        for name in ["Virtual Keyboard", "DeskDive Echo", "uinput", "Loopback"] {
            assert_eq!(source(usb, "0003", name), None);
        }
        for path in [
            "/sys/devices/virtual/input/input9",
            "/sys/devices/virtual/misc/uhid/usb1/input/input9",
            "/sys/devices/platform/vhci_hcd.0/usb1/input/input9",
            "/sys/devices/platform/dummy_hcd.0/usb1/input/input9",
            "/sys/devices/pci0000:00/virtio1/input/input9",
            "/tmp/usb1/input/input9",
        ] {
            assert_eq!(source(Path::new(path), "0003", "USB Keyboard"), None);
        }
    }

    #[test]
    fn opens_nonblocking_read_only_and_does_not_follow_aliases() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("event0");
        File::create(&file).unwrap();
        let fd = open_read_only(&file).unwrap();
        // SAFETY: Both queries take a live fd and no additional argument.
        let flags = unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_GETFL) };
        let fd_flags = unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_GETFD) };
        assert_eq!(flags & libc::O_ACCMODE, libc::O_RDONLY);
        assert_ne!(flags & libc::O_NONBLOCK, 0);
        assert_eq!(fd_flags, libc::FD_CLOEXEC);
        let alias = dir.path().join("event1");
        std::os::unix::fs::symlink(file, &alias).unwrap();
        assert!(open_read_only(&alias).is_err());
    }

    #[test]
    fn duplicate_interfaces_cannot_turn_one_escape_into_two_taps() {
        let mut keyboard = Dedup::default();
        let mut send = |feed, us, value| {
            let sample = read_event(record(us, 1, 1, value).as_slice())
                .unwrap()
                .unwrap();
            keyboard.accept(feed, sample).is_some()
        };
        assert!(send(4, 10_000, 1));
        assert!(!send(5, 10_100, 1));
        assert!(send(4, 11_000, 0));
        assert!(!send(5, 11_100, 0));
        assert!(send(4, 11_200, 1));
        assert!(!send(5, 11_100, 0)); // delayed copy of the first release
        assert!(send(4, 11_400, 0));
    }

    #[test]
    fn identical_motion_on_one_feed_is_real_but_a_mirrored_sample_is_not() {
        let mut mouse = Dedup::default();
        let report = || {
            let mut motion = (0., 0.);
            for (code, delta) in [(0, -1), (1, 2)] {
                assert!(
                    read_sample(
                        record(100, 2, code, delta).as_slice(),
                        false,
                        &mut motion,
                        None
                    )
                    .unwrap()
                    .is_none()
                );
            }
            let sample = read_sample(record(100, 0, 0, 0).as_slice(), false, &mut motion, None)
                .unwrap()
                .unwrap();
            assert_eq!(sample.event.kind, InputKind::Motion { dx: -1., dy: 2. });
            assert_eq!(motion, (0., 0.));
            sample
        };
        assert!(mouse.accept(4, report()).is_some());
        assert!(mouse.accept(5, report()).is_none());
        assert!(mouse.accept(4, report()).is_some());
    }

    #[test]
    fn reports_pointer_and_f8_edges_without_exposing_typed_keys() {
        let kind = |ty, code, value| {
            read_event(record(1, ty, code, value).as_slice())
                .unwrap()
                .map(|s| s.event.kind)
        };
        assert_eq!(
            kind(1, 30, 1),
            Some(InputKind::Key {
                key: "Key".into(),
                pressed: true
            })
        );
        assert_eq!(
            kind(1, 66, 0),
            Some(InputKind::Key {
                key: "F8".into(),
                pressed: false
            })
        );
        assert_eq!(
            kind(1, 0x110, 1),
            Some(InputKind::Button {
                button: MouseButton::Left,
                pressed: true,
                on_overlay: false
            })
        );
        assert_eq!(kind(2, 0, -4), None);
        assert_eq!(kind(2, 1, 6), None);
        assert_eq!(kind(2, 8, -1), Some(InputKind::Scroll { delta: -1 }));
        assert_eq!(kind(0, 0, 0), None);
    }

    /// 12 units per mm, so one unit is about 3.3 motion units.
    pub(super) fn axis(value: i32) -> libc::input_absinfo {
        libc::input_absinfo {
            value,
            minimum: 0,
            maximum: 1500,
            fuzz: 0,
            flat: 0,
            resolution: 12,
        }
    }

    struct Pad {
        touch: Touch,
        ms: u64,
    }

    impl Pad {
        fn new() -> Self {
            let touch = Touch::new([axis(0), axis(0)]).unwrap();
            let mut pad = Self { touch, ms: 1000 };
            // Settle the unknown state at open with one finished contact.
            assert_eq!(pad.frame(0, &[(EV_KEY, BTN_TOUCH, 0)]), []);
            pad
        }

        /// One report, `ms` after the previous one.
        fn frame(&mut self, ms: u64, records: &[(u16, u16, i32)]) -> Vec<InputKind> {
            self.ms += ms;
            let mut kinds = Vec::new();
            for &(ty, code, value) in records.iter().chain(&[(EV_SYN, SYN_REPORT, 0)]) {
                let bytes = record(self.ms * 1000, ty, code, value);
                let mut motion = (0., 0.);
                let sample =
                    read_sample(bytes.as_slice(), true, &mut motion, Some(&mut self.touch));
                kinds.extend(sample.unwrap().map(|s| s.event.kind));
                kinds.extend(self.touch.release.take().map(|s| s.event.kind));
            }
            kinds
        }

        fn down(&mut self, x: i32, y: i32) -> Vec<InputKind> {
            self.frame(
                500,
                &[
                    (EV_KEY, BTN_TOUCH, 1),
                    (EV_KEY, BTN_TOOL_FINGER, 1),
                    (EV_ABS, ABS_X, x),
                    (EV_ABS, ABS_Y, y),
                ],
            )
        }

        fn up(&mut self, ms: u64, tool: u16) -> Vec<InputKind> {
            self.frame(ms, &[(EV_KEY, BTN_TOUCH, 0), (EV_KEY, tool, 0)])
        }
    }

    fn more(tool: u16) -> [(u16, u16, i32); 2] {
        [(EV_KEY, BTN_TOOL_FINGER, 0), (EV_KEY, tool, 1)]
    }

    /// Only one finger stays, and the single-touch axes move to it.
    fn fewer(tool: u16) -> [(u16, u16, i32); 3] {
        [
            (EV_KEY, tool, 0),
            (EV_KEY, BTN_TOOL_FINGER, 1),
            (EV_ABS, ABS_X, 900),
        ]
    }

    fn click(code: u16) -> Vec<InputKind> {
        vec![button(code, true), button(code, false)]
    }

    fn travel(kinds: &[InputKind]) -> f64 {
        let sum = kinds.iter().fold((0., 0.), |sum, kind| match kind {
            InputKind::Motion { dx, dy } => (sum.0 + dx, sum.1 + dy),
            other => panic!("unexpected {other:?}"),
        });
        f64::hypot(sum.0, sum.1)
    }

    #[test]
    fn finger_travel_is_motion_at_1000_units_per_inch() {
        let mut pad = Pad::new();
        // Landing far from the last contact is not travel.
        assert_eq!(pad.down(900, 400), []);
        let mut kinds = Vec::new();
        for step in 1..=12 {
            kinds.extend(pad.frame(20, &[(EV_ABS, ABS_X, 900 + step)]));
        }
        assert_eq!(kinds.len(), 12);
        assert!((travel(&kinds) - 1000. / 25.4).abs() < 1e-9); // 1 mm
        let kinds = pad.frame(20, &[(EV_ABS, ABS_X, 900), (EV_ABS, ABS_Y, 412)]);
        assert!((travel(&kinds) - 2f64.sqrt() * 1000. / 25.4).abs() < 1e-9);
        // A finger at rest, a new position without contact, a long press.
        assert_eq!(pad.frame(20, &[]), []);
        assert_eq!(pad.up(20, BTN_TOOL_FINGER), []);
        assert_eq!(pad.frame(20, &[(EV_ABS, ABS_X, 100)]), []);
        assert_eq!(pad.down(100, 412), []);
        assert_eq!(pad.up(181, BTN_TOOL_FINGER), []);
    }

    #[test]
    fn a_changed_finger_count_never_jumps() {
        let mut pad = Pad::new();
        assert_eq!(pad.down(200, 200), []);
        let second = [
            (EV_KEY, BTN_TOOL_FINGER, 0),
            (EV_KEY, BTN_TOOL_DOUBLETAP, 1),
            (EV_ABS, ABS_X, 1200),
        ];
        assert_eq!(pad.frame(10, &second), []);
        // Multitouch slots alone say nothing. The single-touch axes scroll.
        assert_eq!(pad.frame(10, &[(EV_ABS, 0x2f, 1), (EV_ABS, 0x36, 80)]), []);
        let scroll = pad.frame(10, &[(EV_ABS, ABS_Y, 212)]);
        assert!((travel(&scroll) - 1000. / 25.4).abs() < 1e-9);
        // The first finger lifts, and the axes move to the other one.
        let lifted = [
            (EV_KEY, BTN_TOOL_DOUBLETAP, 0),
            (EV_KEY, BTN_TOOL_FINGER, 1),
            (EV_ABS, ABS_X, 300),
            (EV_ABS, ABS_Y, 700),
        ];
        assert_eq!(pad.frame(10, &lifted), []);
        let rest = pad.frame(10, &[(EV_ABS, ABS_X, 312)]);
        assert!((travel(&rest) - 1000. / 25.4).abs() < 1e-9);
    }

    #[test]
    fn short_still_contacts_are_taps_of_one_to_three_fingers() {
        let mut pad = Pad::new();
        for (tool, tap) in [
            (BTN_TOOL_FINGER, click(BTN_LEFT)),
            (BTN_TOOL_DOUBLETAP, click(BTN_RIGHT)),
            (BTN_TOOL_DOUBLETAP + 1, click(BTN_MIDDLE)),
            (BTN_TOOL_QUADTAP, vec![]),
            (BTN_TOOL_QUINTTAP, vec![]),
        ] {
            assert_eq!(pad.down(500, 500), []);
            let mut kinds = Vec::new();
            if tool != BTN_TOOL_FINGER {
                // The fingers land and lift one after the other. Each one
                // restarts the time limit, so the contact may last longer.
                kinds.extend(pad.frame(50, &more(tool)));
                kinds.extend(pad.frame(170, &fewer(tool)));
            }
            kinds.extend(pad.up(170, BTN_TOOL_FINGER));
            assert_eq!(kinds, tap, "{tool:#x}");
        }
        // Three fingers click even while the others stay. Two do not, and a
        // hold ends every tap until another finger lands.
        let three = BTN_TOOL_DOUBLETAP + 1;
        for (tool, hold, rest, stay, tap) in [
            (three, 180, 0, 400, click(BTN_MIDDLE)),
            (three, 181, 0, 10, vec![]),
            (BTN_TOOL_DOUBLETAP, 100, 0, 181, vec![]),
            (BTN_TOOL_DOUBLETAP, 181, 0, 10, vec![]),
            (BTN_TOOL_DOUBLETAP, 100, 400, 100, click(BTN_RIGHT)),
        ] {
            pad.down(500, 500);
            let mut kinds = pad.frame(rest + 10, &more(tool));
            kinds.extend(pad.frame(hold, &fewer(tool)));
            kinds.extend(pad.up(stay, BTN_TOOL_FINGER));
            assert_eq!(kinds, tap, "{tool:#x} {hold} {stay}");
        }
        // 1.25 mm is still a tap, 1.33 mm is not. Drift back does not undo it.
        for (units, tap) in [(15, click(BTN_LEFT)), (16, vec![])] {
            pad.down(500, 500);
            assert_eq!(pad.frame(10, &[(EV_ABS, ABS_X, 500 + units)]).len(), 1);
            assert_eq!(pad.frame(10, &[(EV_ABS, ABS_X, 500)]).len(), 1);
            assert_eq!(pad.up(10, BTN_TOOL_FINGER), tap);
        }
    }

    #[test]
    fn a_physical_click_is_not_also_a_tap() {
        let mut pad = Pad::new();
        for held_across_lift in [false, true] {
            pad.down(500, 500);
            let press = pad.frame(20, &[(EV_KEY, BTN_LEFT, 1)]);
            assert_eq!(press, [button(BTN_LEFT, true)]);
            if held_across_lift {
                assert_eq!(pad.up(20, BTN_TOOL_FINGER), []);
                // A second finger lands while the button is still down.
                pad.down(600, 500);
            }
            let release = pad.frame(20, &[(EV_KEY, BTN_LEFT, 0)]);
            assert_eq!(release, [button(BTN_LEFT, false)]);
            assert_eq!(pad.up(20, BTN_TOOL_FINGER), []);
        }
        pad.down(500, 500);
        assert_eq!(pad.up(60, BTN_TOOL_FINGER), click(BTN_LEFT));
    }

    #[test]
    fn a_finger_resting_at_open_moves_but_cannot_tap() {
        let mut pad = Pad {
            touch: Touch::new([axis(500), axis(500)]).unwrap(),
            ms: 10,
        };
        assert_eq!(pad.frame(10, &[(EV_ABS, ABS_X, 501)]).len(), 1);
        assert_eq!(pad.up(10, BTN_TOOL_FINGER), []);
        // The same state without a finger must not swallow the first tap.
        pad.touch = Touch::new([axis(500), axis(500)]).unwrap();
        assert_eq!(pad.down(700, 500), []);
        assert_eq!(pad.up(60, BTN_TOOL_FINGER), click(BTN_LEFT));
    }

    #[test]
    fn a_pad_without_resolution_or_range_reports_only_buttons() {
        let broken = |change: fn(&mut libc::input_absinfo)| {
            let mut bad = axis(0);
            change(&mut bad);
            Touch::new([bad, axis(0)]).is_none() && Touch::new([axis(0), bad]).is_none()
        };
        assert!(broken(|a| a.resolution = 0));
        assert!(broken(|a| a.resolution = -1));
        assert!(broken(|a| a.maximum = 0));
        let mut kinds = Vec::new();
        for (ty, code, value) in [
            (EV_KEY, BTN_TOUCH, 1),
            (EV_ABS, ABS_X, 900),
            (EV_SYN, SYN_REPORT, 0),
            (EV_KEY, BTN_LEFT, 1),
            (EV_KEY, BTN_TOUCH, 0),
            (EV_SYN, SYN_REPORT, 0),
        ] {
            let bytes = record(100, ty, code, value);
            let sample = read_sample(bytes.as_slice(), true, &mut (0., 0.), None).unwrap();
            kinds.extend(sample.map(|s| s.event.kind));
        }
        assert_eq!(kinds, [button(BTN_LEFT, true)]);
    }

    #[test]
    fn eof_truncation_and_syn_dropped_are_monitor_loss() {
        for bytes in [vec![], vec![0; 5], record(0, 0, 3, 0)] {
            assert!(read_event(bytes.as_slice()).is_err());
        }
    }

    #[test]
    fn preserves_kernel_read_errors() {
        let dir = tempfile::tempdir().unwrap();
        let reader = File::open(dir.path()).unwrap();
        assert!(matches!(
            read_event(reader),
            Err(e) if e.raw_os_error() == Some(libc::EISDIR)
        ));
    }

    #[test]
    fn probe_in_counts_readable_devices_and_requires_escape_or_propagates_errors() {
        let dir = tempfile::tempdir().unwrap();
        File::create(dir.path().join("event0")).unwrap();
        File::create(dir.path().join("event1")).unwrap();
        File::create(dir.path().join("mouse0")).unwrap();

        let open = |path: &Path| {
            let file = File::open(path)?;
            Ok(Some(if path.ends_with("event0") {
                Device {
                    file,
                    group: "keyboard".into(),
                    escape: true,
                    buttons_only: false,
                    touch: None,
                }
            } else {
                Device {
                    file,
                    group: "clickpad".into(),
                    escape: false,
                    buttons_only: true,
                    touch: None,
                }
            }))
        };
        assert_eq!(probe_in(dir.path(), open).unwrap(), 2);

        fs::remove_file(dir.path().join("event0")).unwrap();
        let no_escape = probe_in(dir.path(), open).unwrap_err();
        assert!(
            no_escape
                .to_string()
                .contains("no verified evdev Escape key")
        );

        let denied = probe_in(dir.path(), |_| {
            Err(io::Error::from(io::ErrorKind::PermissionDenied))
        })
        .unwrap_err();
        assert_eq!(denied.kind(), io::ErrorKind::PermissionDenied);
    }

    #[tokio::test(start_paused = true)]
    async fn escape_edges_use_receipt_time_and_wrapping_kernel_intervals() {
        let t0 = u64::from(u32::MAX) * 1000 - 500;
        let mut bytes = record(t0, 1, 1, 1);
        bytes.extend(record(t0 + 20_000, 1, 1, 2));
        bytes.extend(record(t0 + 52_000, 1, 1, 0));
        let mut input = bytes.as_slice();
        let down = read_event(&mut input).unwrap().unwrap().event;
        assert_eq!(down.source, InputSource::Physical);
        assert_eq!(down.at, Instant::now());
        assert_eq!(
            down.kind,
            InputKind::Key {
                key: "Escape".into(),
                pressed: true
            }
        );
        assert!(read_event(&mut input).unwrap().is_none());
        tokio::time::advance(Duration::from_millis(220)).await;
        let up = read_event(&mut input).unwrap().unwrap().event;
        assert_eq!(
            up.kind,
            InputKind::Key {
                key: "Escape".into(),
                pressed: false
            }
        );
        assert_eq!(up.at - down.at, Duration::from_millis(220));
        assert_eq!(
            up.server_time_ms
                .unwrap()
                .wrapping_sub(down.server_time_ms.unwrap()),
            52
        );
    }
}
