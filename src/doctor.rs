//! Public checks send no credentials. Only --auth uses the configured transport and keys.
use std::{
    collections::BTreeSet,
    io::{self, Write},
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};

use deskdive::{
    config::{AppConfig, CredentialsStore, EnvFileStore},
    desktop::{Capabilities, CaptureRequest},
    diagnostics::{ModelEvidence, RoutedProbeError, probe_routed},
    i18n::{I18nCatalog, Locale, MsgKey, MsgKey::*},
    models::ModelError,
    overlay::{self, PillState, Scene},
    recording::{self, RecordingErrorCode},
};
#[cfg(target_os = "linux")]
use deskdive::{desktop::DesktopBackend, session::Outcome};
use futures::{FutureExt, StreamExt};
use serde::Serialize;
use tokio::{process::Command, time::timeout};
use url::Url;

/// Only the original English text is part of the diagnostics wire format.
#[derive(Serialize)]
#[serde(transparent)]
struct CheckText {
    english: String,
    #[serde(skip)]
    key: Option<MsgKey>,
    #[serde(skip)]
    arg: Option<CheckArg>,
}

enum CheckArg {
    Slot(&'static str, String),
    Context(String),
}

impl CheckText {
    fn translated(english: impl Into<String>, key: MsgKey) -> Self {
        Self {
            english: english.into(),
            key: Some(key),
            arg: None,
        }
    }

    fn availability(english: impl Into<String>, ok: bool) -> Self {
        Self::translated(
            english,
            if ok {
                DoctorDetailAvailable
            } else {
                DoctorDetailUnavailable
            },
        )
    }

    fn with_arg(mut self, slot: &'static str, value: impl ToString) -> Self {
        self.arg = Some(CheckArg::Slot(slot, value.to_string()));
        self
    }

    fn with_context(mut self, value: impl Into<String>) -> Self {
        self.arg = Some(CheckArg::Context(value.into()));
        self
    }

    fn render(&self, catalog: I18nCatalog) -> String {
        let Some(key) = self.key else {
            return self.english.clone();
        };
        let text = catalog.text(key);
        match &self.arg {
            Some(CheckArg::Slot(slot, value)) => text.replace(slot, value),
            Some(CheckArg::Context(value)) => format!("{text} ({value})"),
            None if catalog.locale == Locale::En && key != DoctorCheckRealtimeAuth => {
                self.english.clone()
            }
            None => text.to_owned(),
        }
    }
}

impl From<MsgKey> for CheckText {
    fn from(key: MsgKey) -> Self {
        Self::translated(I18nCatalog::new(Locale::En).text(key), key)
    }
}

impl From<String> for CheckText {
    fn from(english: String) -> Self {
        Self {
            english,
            key: None,
            arg: None,
        }
    }
}

impl From<&str> for CheckText {
    fn from(english: &str) -> Self {
        Self::from(english.to_owned())
    }
}

#[derive(Serialize)]
struct Check {
    name: CheckText,
    ok: bool,
    detail: CheckText,
    fix: Option<String>,
}

#[derive(Default)]
pub(crate) struct Report(Vec<Check>);

impl Report {
    fn check(
        &mut self,
        name: impl Into<CheckText>,
        ok: bool,
        detail: impl Into<CheckText>,
        fix: impl Into<String>,
    ) {
        self.0.push(Check {
            name: name.into(),
            ok,
            detail: detail.into(),
            fix: (!ok).then(|| fix.into()),
        });
    }

    fn print(&self, json: bool, locale: Locale) -> io::Result<()> {
        let mut out = io::stdout().lock();
        if json {
            let mut next = Vec::new();
            for fix in self.0.iter().filter_map(|c| c.fix.as_deref()) {
                if !next.contains(&fix) {
                    next.push(fix);
                }
            }
            let status = if next.is_empty() { "ok" } else { "issues" };
            if next.is_empty() {
                next.push("deskdive run --text-only");
            }
            serde_json::to_writer(
                &mut out,
                &serde_json::json!({
                    "status":status, "checks":self.0, "next_steps":next
                }),
            )?;
            return writeln!(out);
        }
        let catalog = I18nCatalog::new(locale);
        writeln!(out, "{}", catalog.text(DoctorTitle))?;
        for check in &self.0 {
            let status = catalog.text(if check.ok {
                DoctorStatusOk
            } else {
                DoctorStatusMissing
            });
            writeln!(
                out,
                "[{status}] {} {}",
                check.name.render(catalog),
                check.detail.render(catalog)
            )?;
            if let Some(fix) = &check.fix {
                writeln!(
                    out,
                    "  {}",
                    catalog.text(DoctorFixPrefix).replace("{fix}", fix)
                )?;
            }
        }
        Ok(())
    }
}

async fn executable(command: &mut Command) -> bool {
    let probe = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .status();
    matches!(timeout(Duration::from_secs(3), probe).await, Ok(Ok(status)) if status.success())
}

fn worker_python(directory: &str, windows: bool) -> PathBuf {
    // Installed binaries must never probe paths on the build machine.
    if windows {
        // cmd treats a forward slash in the executable name as a switch.
        let base = directory.trim_end_matches(['/', '\\']).replace('/', "\\");
        if base.is_empty() {
            PathBuf::from(r"Scripts\python.exe")
        } else {
            PathBuf::from(format!(r"{base}\Scripts\python.exe"))
        }
    } else {
        Path::new(directory).join("bin/python")
    }
}

async fn worker(report: &mut Report, name: &str, minor: u8, modules: &str) {
    let directory = format!("engine/{name}/.venv");
    let python = worker_python(&directory, cfg!(windows));
    // Do not import CUDA or load weights in the diagnostic process.
    let check = format!(
        "import sys, importlib.util as u; sys.exit(0 if sys.version_info[:2] == (3,{minor}) and all(u.find_spec(m) for m in '{modules}'.split()) else 1)"
    );
    let ok = executable(Command::new(&python).args(["-I", "-c", &check])).await;
    let install = format!(
        "{} -m pip install -r engine/{name}/requirements.txt",
        python.display()
    );
    let fix = if python.exists() {
        install
    } else if cfg!(windows) {
        // Let cmd handle && even when pasted into Windows PowerShell 5.1.
        format!(r#"cmd.exe /d /c "py -3.{minor} -m venv {directory} && {install}""#)
    } else {
        format!("python3.{minor} -m venv {directory} && {install}")
    };
    report.check(
        directory,
        ok,
        CheckText::availability(format!("(optional Python 3.{minor} worker)"), ok)
            .with_context(format!("Python 3.{minor}")),
        fix,
    );
}

#[cfg(target_os = "linux")]
const DISPLAY_FIX: &str = "Check the X11 session and its extensions on the current DISPLAY";
#[cfg(not(target_os = "linux"))]
const DISPLAY_FIX: &str = "deskdive run --headless --text-only";
const WAYLAND_FIX: &str =
    "deskdive doctor --session wayland (or sign in on Xorg with --session x11)";

#[cfg(target_os = "linux")]
struct X11SocketEvidence {
    read_only_mount: Option<bool>,
    local_x0: bool,
}

#[cfg(target_os = "linux")]
impl X11SocketEvidence {
    fn probe() -> Self {
        use std::{ffi::CStr, mem::MaybeUninit, os::unix::fs::FileTypeExt};

        fn read_only(path: &CStr) -> io::Result<bool> {
            let mut st = MaybeUninit::uninit();
            // SAFETY: The path is NUL-terminated and statvfs fills st on success.
            let st = unsafe {
                if libc::statvfs(path.as_ptr(), st.as_mut_ptr()) != 0 {
                    return Err(io::Error::last_os_error());
                }
                st.assume_init()
            };
            Ok((st.f_flag & libc::ST_RDONLY) != 0)
        }

        let read_only_mount = match read_only(c"/tmp/.X11-unix") {
            Err(e) if e.kind() == io::ErrorKind::NotFound => read_only(c"/tmp"),
            result => result,
        }
        .ok();
        let local_x0 = std::fs::symlink_metadata("/tmp/.X11-unix/X0")
            .is_ok_and(|meta| meta.file_type().is_socket());
        Self {
            read_only_mount,
            local_x0,
        }
    }
}

#[cfg(target_os = "linux")]
fn x11_diagnostic(
    outcome: Outcome,
    evidence: X11SocketEvidence,
) -> Option<(CheckText, &'static str)> {
    let reason = match outcome {
        Outcome::Headless => None,
        Outcome::Unreachable { reason } => Some(reason),
        _ => return None,
    };
    let mount = match evidence.read_only_mount {
        Some(true) => "/tmp/.X11-unix is on a read-only mount.",
        Some(false) => "/tmp/.X11-unix is on a read-write mount.",
        None => "Could not determine whether the X11 socket directory is writable.",
    };
    let (hint, fix) = match (evidence.local_x0, evidence.read_only_mount) {
        (true, _) => (
            "X0 is a local socket. If access is refused, check the graphical session and X11 access settings.",
            "DISPLAY=:0 deskdive doctor --session x11",
        ),
        (false, Some(false)) => (
            "If the socket directory is writable, xvfb-run can provide a temporary display.",
            "xvfb-run -a deskdive doctor",
        ),
        (false, _) => (
            "No local X0 socket found.",
            "deskdive run --headless --text-only",
        ),
    };
    let note = format!("{mount} {hint}");
    let detail = match reason {
        Some(reason) => CheckText::from(format!("{reason} ({note})")),
        None => {
            CheckText::translated(format!("unset. {note}"), DoctorDetailMissing).with_context(note)
        }
    };
    Some((detail, fix))
}

#[cfg(target_os = "linux")]
fn report_x11_failure(report: &mut Report, name: impl Into<CheckText>, outcome: Outcome) {
    if let Some((detail, fix)) = x11_diagnostic(outcome, X11SocketEvidence::probe()) {
        report.check(name, false, detail, fix);
    }
}

#[cfg(target_os = "linux")]
/// Returns whether the server is XWayland, which an explicit `--session x11`
/// does not reveal.
fn extensions(report: &mut Report, display: &str) -> bool {
    use x11rb::protocol::xproto::ConnectionExt;
    let Ok((conn, _)) = x11rb::connect(Some(display)) else {
        return false;
    };
    let present = |name: &str| {
        conn.query_extension(name.as_bytes())
            .is_ok_and(|reply| reply.reply().is_ok_and(|r| r.present))
    };
    for name in [
        "RANDR",
        "MIT-SHM",
        "XTEST",
        "XInputExtension",
        "SHAPE",
        "RENDER",
        "XFIXES",
        "Composite",
        "XKEYBOARD",
    ] {
        let available = present(name);
        report.check(
            format!("X11 {name}"),
            available,
            if available {
                CheckText::from(DoctorDetailAvailable)
            } else {
                CheckText::translated("unavailable on this server", DoctorDetailUnavailable)
            },
            DISPLAY_FIX,
        );
    }
    present("XWAYLAND")
}

/// XWayland's root holds no native Wayland windows, so its capture can succeed
/// with nothing in it. On a real X11 server a black screen is a valid frame.
fn x11_image(report: &mut Report, xwayland: bool, frame: &image::RgbaImage) {
    if xwayland && deskdive::frame::is_blank(frame) {
        report.check(
            "X11 image",
            false,
            "the captured XWayland frame is entirely black",
            "use --session wayland for capture. XWayland cannot see native Wayland windows",
        );
    }
}

fn supervised_actions(report: &mut Report, ready: bool, detail: &str, fix: &str) {
    report.check(
        DoctorCheckSupervisedActions,
        ready,
        CheckText::availability(detail, ready),
        fix,
    );
}

fn input_checks(
    report: &mut Report,
    caps: Capabilities,
    monitor_live: bool,
    captured: bool,
    xwayland: bool,
) {
    let fix = if xwayland {
        "deskdive doctor --session wayland (or sign in on Xorg)"
    } else {
        DISPLAY_FIX
    };
    // Preserve the existing wire name and its meaning as a raw backend probe.
    report.check(
        DoctorCheckInputInjection,
        caps.input_injection,
        if !caps.input_injection {
            CheckText::availability("unavailable (raw capability)", false)
        } else if xwayland {
            CheckText::from("available for XWayland windows only")
        } else {
            CheckText::availability("available (raw capability)", true)
        },
        fix,
    );
    let blocked = if !caps.input_injection {
        Some("input injection unavailable")
    } else if !caps.physical_input_monitoring || !monitor_live {
        Some("physical input monitor unavailable")
    } else if caps
        .intervention
        .is_none_or(|proof| proof.relinquishment_bound > Duration::from_millis(100))
    {
        Some("physical takeover within 100 ms unverified")
    } else if !caps.capture || !captured {
        Some("desktop capture unavailable")
    } else {
        None
    };
    let ready = if xwayland {
        "ready for XWayland windows only"
    } else {
        "ready"
    };
    supervised_actions(report, blocked.is_none(), blocked.unwrap_or(ready), fix);
}

#[cfg(all(target_os = "linux", feature = "wayland"))]
fn remote_desktop(report: &mut Report, types: Option<u32>) {
    let Some(mask) = types else {
        report.check(
            DoctorCheckRemoteDesktop,
            false,
            DoctorDetailUnavailable,
            "busctl --user get-property org.freedesktop.portal.Desktop /org/freedesktop/portal/desktop org.freedesktop.portal.RemoteDesktop AvailableDeviceTypes",
        );
        return;
    };
    let mut devices = Vec::new();
    for (bit, name) in [(1, "KEYBOARD"), (2, "POINTER"), (4, "TOUCHSCREEN")] {
        if mask & bit != 0 {
            devices.push(name.to_owned());
        }
    }
    // Preserve a reported zero and any bits this version does not recognize.
    if mask == 0 || mask & !7 != 0 {
        devices.push(format!("{:#x}", mask & !7));
    }
    let devices = devices.join(", ");
    report.check(
        DoctorCheckRemoteDesktop,
        true,
        CheckText::translated(
            format!("advertised devices: {devices} (passive query only)"),
            DoctorDetailDeviceTypes,
        )
        .with_arg("{devices}", devices),
        "",
    );
}

#[cfg(all(target_os = "linux", feature = "wayland"))]
fn wayland_input_monitor(
    report: &mut Report,
    enabled: bool,
    probe: impl FnOnce() -> io::Result<usize>,
) {
    if !enabled {
        report.check(
            "Wayland input monitor",
            false,
            "evdev disabled (opt-in via [control] wayland_monitor = true)",
            "Set [control] wayland_monitor = true to check read-only device access",
        );
        return;
    }
    match probe().and_then(|count| match count {
        0 => Err(io::Error::other("no verified evdev Escape key")),
        _ => Ok(count),
    }) {
        Ok(count) => {
            let noun = if count == 1 { "device" } else { "devices" };
            report.check(
                "Wayland input monitor",
                true,
                format!("{count} readable evdev {noun} (verified Escape key, read-only probe, live takeover unverified)"),
                "",
            );
        }
        Err(err) => {
            let fix = if err.kind() == io::ErrorKind::PermissionDenied {
                "grant read access to /dev/input/event* (for example, add your user to the input group or configure a local udev ACL) for [control] wayland_monitor = true"
            } else {
                "attach a physical keyboard readable under /dev/input/event* or set [control] wayland_monitor = false"
            };
            report.check(
                "Wayland input monitor",
                false,
                format!("Wayland evdev: {err}"),
                fix,
            );
        }
    }
}

#[cfg(all(target_os = "linux", feature = "wayland"))]
fn wayland_bluetooth(report: &mut Report, enabled: bool, devices: usize) {
    if enabled && devices != 0 {
        report.check(
            "Wayland Bluetooth input",
            true,
            format!(
                "Warning: {devices} Bluetooth input device(s) not monitored. Using them does not pause DeskDive. Take over with a built-in or USB device"
            ),
            "",
        );
    }
}

/// What the compositor offers for native input.
#[cfg(target_os = "linux")]
#[derive(Clone, Copy, Default)]
struct WaylandInput {
    /// Virtual pointer and virtual keyboard. `None` without an answer.
    protocols: Option<(bool, bool)>,
    /// `None` outside Hyprland.
    window_checks: Option<bool>,
    /// Whether keys of a killed DeskDive are released.
    #[cfg(feature = "wayland")]
    releases_keys: Option<bool>,
}

#[cfg(target_os = "linux")]
fn wayland_input(
    report: &mut Report,
    control: &deskdive::config::ControlSettings,
    input: WaylandInput,
) {
    let opted_in = control.wayland_input && control.wayland_monitor;
    #[cfg(feature = "wayland")]
    {
        for (name, protocol, offered) in [
            (
                "Wayland virtual pointer",
                "zwlr_virtual_pointer_manager_v1",
                input.protocols.map(|p| p.0),
            ),
            (
                "Wayland virtual keyboard",
                "zwp_virtual_keyboard_manager_v1",
                input.protocols.map(|p| p.1),
            ),
        ] {
            report.check(
                name,
                offered == Some(true),
                match offered {
                    Some(true) => format!("{protocol} available"),
                    Some(false) => format!("no {protocol} on this compositor"),
                    None => format!("could not verify {protocol}"),
                },
                "native input needs Hyprland",
            );
        }
        report.check(
            "Wayland window checks",
            input.window_checks == Some(true),
            match input.window_checks {
                Some(true) => "Hyprland reports windows, layers and monitors",
                Some(false) => "Hyprland gave no complete answer on its request socket",
                None => "available on Hyprland only",
            },
            "check that HYPRLAND_INSTANCE_SIGNATURE belongs to this session",
        );
        if opted_in && input.releases_keys == Some(false) {
            report.check(
                "Wayland key release",
                true,
                "Warning: if DeskDive is killed while it types, Hyprland keeps repeating the key until you press another one. To prevent this, turn on input:virtualkeyboard:release_pressed_on_close in your Hyprland config",
                "",
            );
        }
    }
    let offered = input.protocols == Some((true, true)) && input.window_checks == Some(true);
    let (detail, fix) = match (offered, opted_in) {
        (true, true) => ("mouse and keyboard on native Wayland (raw capability)", ""),
        (true, false) => (
            "native Wayland input is off",
            "Set [control] wayland_input = true and wayland_monitor = true for mouse and keyboard input on Hyprland",
        ),
        (false, _) => (
            "raw injection unavailable on native Wayland",
            "use --session x11 to drive XWayland windows only",
        ),
    };
    report.check(
        DoctorCheckInputInjection,
        offered && opted_in,
        CheckText::availability(detail, offered && opted_in),
        fix,
    );
    supervised_actions(
        report,
        false,
        if offered && opted_in {
            "native Wayland actions need a live input monitor, which doctor does not start"
        } else {
            "native Wayland actions unavailable. Readable evdev devices do not prove live takeover"
        },
        "use --session x11 to drive XWayland windows only",
    );
}

#[cfg(target_os = "linux")]
fn wayland_input_checks(report: &mut Report, control: &deskdive::config::ControlSettings) {
    let enabled = control.wayland_monitor;
    #[cfg(feature = "wayland")]
    let input = WaylandInput {
        protocols: deskdive::desktop::wayland::has_virtual_input(),
        window_checks: deskdive::desktop::wayland::has_window_checks(),
        releases_keys: deskdive::desktop::wayland::releases_keys_on_close(),
    };
    #[cfg(not(feature = "wayland"))]
    let input = WaylandInput::default();
    wayland_input(report, control, input);
    #[cfg(feature = "wayland")]
    wayland_input_monitor(
        report,
        enabled,
        deskdive::desktop::wayland::probe_evdev_monitor,
    );
    #[cfg(feature = "wayland")]
    wayland_bluetooth(
        report,
        enabled,
        deskdive::desktop::wayland::unmonitored_bluetooth_devices(),
    );
    #[cfg(not(feature = "wayland"))]
    report.check(
        "Wayland input monitor",
        false,
        if enabled {
            "evdev unavailable in this build"
        } else {
            "evdev disabled"
        },
        "Wayland input monitoring requires --features wayland and [control] wayland_monitor = true",
    );
}

/// Probe the overlay independently, even if capture needs additional tools.
#[cfg(target_os = "linux")]
async fn wayland_display(
    report: &mut Report,
    request: CaptureRequest,
    exclusions: &[String],
) -> Result<(), super::Error> {
    use deskdive::session::Session;
    #[cfg(feature = "wayland")]
    {
        use deskdive::desktop::wayland::CaptureTool;
        remote_desktop(
            report,
            deskdive::diagnostics::remote_desktop_device_types().await,
        );
        let shell = deskdive::desktop::wayland::has_layer_shell();
        let detail = match shell {
            Some(true) => {
                "zwlr_layer_shell_v1 available for a transparent, click-through Guide overlay"
            }
            Some(false) => {
                "no zwlr_layer_shell_v1 — capture + terminal/MCP mode only (typical on stock GNOME)"
            }
            None => "could not verify zwlr_layer_shell_v1 on the current compositor",
        };
        report.check(
            "Wayland overlay",
            shell == Some(true),
            detail,
            "use Guide/DryRun preview in the terminal or X11/wlroots for an on-screen overlay",
        );
        // Both paths can open a ScreenCast chooser, including KWin's fallback.
        // Only check prerequisites here, without constructing a capture session.
        let prerequisite = match CaptureTool::detect() {
            CaptureTool::Portal => Some((
                "gst-inspect-1.0",
                "pipewiresrc",
                "Check the GStreamer PipeWire plugin",
            )),
            CaptureTool::KWin => {
                let registration = deskdive::desktop::kwin::inspect_current();
                report.check(
                    "KWin desktop entry",
                    registration.ok,
                    registration.detail,
                    registration.fix.unwrap_or_default(),
                );
                if registration.ok {
                    return Ok(());
                }
                Some(("spectacle", "--version", "deskdive register"))
            }
            _ => None,
        };
        if let Some((program, arg, fix)) = prerequisite {
            let present = executable(Command::new(program).arg(arg)).await;
            report.check(
                CheckText::translated("Wayland capture", CheckCapture)
                    .with_context(format!("{program} {arg}")),
                present,
                CheckText::availability(format!("{program} {arg} (capture not tested)"), present),
                fix,
            );
            return Ok(());
        }
    }
    let fix = "check that grim is installed and the compositor supports screen capture";

    let desktop = match deskdive::desktop::desktop_for(Session::Wayland) {
        Ok(desktop) => desktop,
        Err(e) => {
            report.check("Wayland capture", false, e.to_string(), fix);
            return Ok(());
        }
    };
    desktop.configure_exclusions(exclusions)?;
    let obs = match desktop.observe(request).await {
        Ok(obs) => obs,
        Err(e) => {
            report.check("Wayland capture", false, e.to_string(), fix);
            return Ok(());
        }
    };
    let via = desktop.capture_backend().unwrap_or("Wayland capture");
    report.check("Wayland capture", true, format!("via {via}"), "");
    #[cfg(feature = "wayland")]
    if let Some(hint) =
        deskdive::desktop::wayland::WaylandDesktop::blank_capture_diagnostic(&obs.frame)
    {
        report.check(
            "Wayland image",
            false,
            "the captured frame is entirely black",
            hint,
        );
    }
    for m in &obs.monitors {
        let b = m.bounds;
        report.check(
            CheckText::translated(format!("Monitor {}", m.id), DoctorCheckMonitor)
                .with_arg("{id}", &m.id),
            true,
            format!(
                "{}x{} at ({}, {}) · {:.2}x{}",
                b.width,
                b.height,
                b.x,
                b.y,
                m.scale_factor,
                if m.primary { " primary" } else { "" }
            ),
            "",
        );
    }
    Ok(())
}

async fn display(
    report: &mut Report,
    hud: overlay::HudOptions,
    request: CaptureRequest,
    exclusions: &[String],
    _control: &deskdive::config::ControlSettings,
) -> Result<(), super::Error> {
    #[cfg(target_os = "linux")]
    let (desktop, xwayland, xwayland_server) = {
        use deskdive::session::{self, Session};
        let xwayland = match session::resolve() {
            Outcome::Headless => {
                report_x11_failure(
                    report,
                    CheckText::translated("DISPLAY", DoctorCheckDisplay).with_context("DISPLAY"),
                    Outcome::Headless,
                );
                return Ok(());
            }
            outcome @ Outcome::Unreachable { .. } => {
                report_x11_failure(report, DoctorCheckDisplay, outcome);
                return Ok(());
            }
            Outcome::NeedsChoice { reason, .. } => {
                report.check(
                    DoctorCheckDisplay,
                    false,
                    reason,
                    "deskdive doctor --session wayland (or --session x11)",
                );
                return Ok(());
            }
            Outcome::Unsupported {
                session,
                how,
                reason,
            } => {
                report.check(DoctorCheckDisplay, true, format!("{session}, {how}"), "");
                report.check(
                    format!("{session} support"),
                    false,
                    reason,
                    "cargo install --locked --features wayland --git https://github.com/lymvista/DeskDive",
                );
                if session == Session::Wayland {
                    wayland_input_checks(report, _control);
                }
                return Ok(());
            }
            Outcome::Ready {
                session,
                how,
                control,
            } => {
                report.check(DoctorCheckDisplay, true, format!("{session}, {how}"), "");
                if let Some(note) = control.note {
                    report.check(DoctorCheckDisplayControl, true, note, "");
                }
                if control.backend == Session::Wayland {
                    wayland_input_checks(report, _control);
                    return wayland_display(report, request, exclusions).await;
                }
                session == Session::Wayland && control.backend == Session::X11
            }
        };
        let Some(display) = session::x11_display() else {
            report_x11_failure(report, "DISPLAY", Outcome::Headless);
            return Ok(());
        };
        // An explicit --session x11 skips the resolver's reachability check.
        let desktop = match deskdive::desktop::X11Desktop::new() {
            Ok(desktop) => desktop,
            Err(e) if xwayland => {
                report.check(DoctorCheckDesktop, false, e.to_string(), WAYLAND_FIX);
                return Ok(());
            }
            Err(e @ deskdive::desktop::DesktopError::Unavailable(_)) => {
                report_x11_failure(
                    report,
                    DoctorCheckDesktop,
                    Outcome::Unreachable {
                        reason: e.to_string(),
                    },
                );
                return Ok(());
            }
            Err(e) => return Err(e.into()),
        };
        report.check("DISPLAY", true, display, "");
        let xwayland_server = extensions(report, display);
        (desktop, xwayland, xwayland || xwayland_server)
    };
    #[cfg(not(target_os = "linux"))]
    let (desktop, xwayland, xwayland_server) =
        (deskdive::desktop::platform_desktop()?, false, false);
    desktop.configure_exclusions(exclusions)?;
    let caps = desktop.capabilities();
    let monitoring = caps.physical_input_monitoring
        && !matches!(
            desktop.events().next().now_or_never(),
            Some(None | Some(Err(_)))
        );
    report.check(
        if cfg!(target_os = "linux") {
            CheckText::translated("XI2 physical input monitoring", DoctorCheckInputMonitor)
                .with_context("XI2")
        } else {
            CheckText::from(DoctorCheckInputMonitor)
        },
        monitoring,
        if monitoring {
            DoctorDetailActive
        } else {
            DoctorDetailUnavailable
        },
        DISPLAY_FIX,
    );
    let observation = desktop.observe(request.clone()).await;
    input_checks(report, caps, monitoring, observation.is_ok(), xwayland);
    let obs = observation?;
    x11_image(report, xwayland_server, &obs.frame);
    for m in &obs.monitors {
        let b = m.bounds;
        report.check(
            CheckText::translated(format!("Monitor {}", m.id), DoctorCheckMonitor)
                .with_arg("{id}", &m.id),
            true,
            format!(
                "{}x{} at ({}, {}) · {:.1} DPI ({:.2}x){}",
                b.width,
                b.height,
                b.x,
                b.y,
                m.scale_factor * 96.,
                m.scale_factor,
                if m.primary { " primary" } else { "" }
            ),
            "",
        );
    }
    let overlay = overlay::platform_overlay_with_options(hud)?;
    overlay
        .present_hud(
            Scene {
                revision: 0,
                bounds: obs.bounds,
                shapes: vec![],
                pill: PillState::Ready,
            },
            Default::default(),
        )
        .await?;
    overlay.hide_for_capture().await?;
    let requested = overlay.hud_diagnostics().map(|(_, strategy)| strategy);
    let capture = desktop.observe(request).await;
    overlay.restore_after_capture().await?;
    // The guarded read may have retired a failed MIT-SHM segment.
    #[cfg(target_os = "linux")]
    report.check(
        "X11 capture",
        true,
        if desktop.uses_shm() {
            "via MIT-SHM"
        } else {
            "via GetImage"
        },
        "",
    );
    let clean = capture?;
    let diag = overlay.hud_diagnostics();
    let mode = if let Some((scale, strategy)) = diag {
        report.check(DoctorCheckHudScale, true, format!("{scale:.2}x"), "");
        if requested == Some(overlay::CaptureStrategy::Reconstruct)
            && strategy == overlay::CaptureStrategy::Hide
        {
            "Reconstruct used the Hide fallback for this cycle check".to_owned()
        } else if strategy == overlay::CaptureStrategy::Hide && !caps.capture_exclusion {
            "Hide fallback capture cycle check (HUD hidden during capture)".to_owned()
        } else {
            format!("{strategy:?} capture cycle check")
        }
    } else {
        "No native HUD".to_owned()
    };
    let exclusion_ok = clean.bounds == obs.bounds
        && !clean.frame.is_empty()
        && (caps.capture_exclusion
            || matches!(
                diag,
                Some((
                    _,
                    overlay::CaptureStrategy::Native
                        | overlay::CaptureStrategy::Hide
                        | overlay::CaptureStrategy::Reconstruct
                ))
            ));
    report.check(DoctorCheckCaptureExclusion, exclusion_ok, mode, DISPLAY_FIX);
    Ok(())
}

fn key_fix(key: &str) -> String {
    if cfg!(windows) {
        format!(
            "$env:{key} = [System.Net.NetworkCredential]::new('', (Read-Host '{key}' -AsSecureString)).Password"
        )
    } else {
        format!("read -rs -p '{key} ' {key} && export {key}")
    }
}

pub use deskdive::diagnostics::{ProbeFailure, probe};

fn probe_detail(error: &ProbeFailure) -> CheckText {
    let key = match error {
        ProbeFailure::Endpoint => ModelsInvalidEndpoint,
        ProbeFailure::Dns => ProbeDns,
        ProbeFailure::Tcp => ProbeTcp,
        ProbeFailure::Tls => ProbeTls,
        ProbeFailure::Http => ProbeHttp,
        ProbeFailure::WebSocket => ProbeWebSocket,
        ProbeFailure::Status(status) | ProbeFailure::WebSocketStatus(status) => {
            return CheckText::translated(error.to_string(), ProbeStatus)
                .with_arg("{status}", status);
        }
    };
    CheckText::translated(error.to_string(), key)
}

fn local(url: &Url) -> bool {
    match url.host() {
        Some(url::Host::Domain(host)) => host == "localhost",
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    }
}

fn selected_providers(
    config: &AppConfig,
    all_routes: bool,
) -> Result<Vec<(&str, deskdive::config::ProviderConfig)>, ModelError> {
    let mut selected = Vec::new();
    for (role, route) in config.routing.iter() {
        if let Some(provider) = config.active_provider(role, route)? {
            let resolved = (route.provider(), provider);
            if !selected.contains(&resolved) {
                selected.push(resolved);
            }
        }
    }
    if all_routes {
        for (name, provider) in &config.providers {
            if !selected.iter().any(|(active, _)| active == name) {
                selected.push((name, provider.clone()));
            }
        }
    }
    Ok(selected)
}

pub(crate) async fn models(
    report: &mut Report,
    config: &AppConfig,
    store: &dyn CredentialsStore,
    all_routes: bool,
) -> Result<(), ModelError> {
    let selected = selected_providers(config, all_routes)?;
    let audio = all_routes || config.routing.speech.provider() != "disabled";
    let mut endpoints = BTreeSet::new();
    let mut dexter = false;
    let mut vlx = false;
    for (_, provider) in &selected {
        let profile = provider.profile();
        let key = profile.credential_env();
        let fix = key
            .map(key_fix)
            .unwrap_or_else(|| "Check provider credentials".into());
        let label = provider
            .credential_name
            .as_deref()
            .or(key)
            .map(CheckText::from)
            .unwrap_or_else(|| DoctorCheckCredentials.into());
        match store.resolve(provider) {
            Ok((Some(_), _)) => report.check(label, true, DoctorDetailPresent, ""),
            Ok((None, _)) => {}
            Err(ModelError::MissingEnv { .. }) => {
                report.check(label, false, DoctorDetailMissing, fix)
            }
            Err(_) => report.check(
                label,
                false,
                CheckText::translated("credentials file unavailable", DoctorDetailUnavailable),
                "Check credentials file ownership and permissions",
            ),
        }
        if matches!(
            profile.adapter.as_str(),
            "disabled" | "os" | "direct" | "passthrough"
        ) {
            continue;
        }
        let Ok(url) = profile.probe_url() else {
            report.check(
                DoctorCheckEndpoint,
                false,
                DoctorDetailMissing,
                "Configure the provider endpoint",
            );
            continue;
        };
        if local(&url) {
            dexter |= profile.adapter == "vla-msgpack";
            vlx |= matches!(provider.kind.as_str(), "vlx" | "os_then_vlx");
        }
        // Public probes intentionally exclude model query parameters.
        let mut url = url;
        url.set_query(None);
        endpoints.insert(url);
    }
    #[cfg(target_os = "linux")]
    if audio {
        for program in ["arecord", "aplay"] {
            report.check(
                program,
                executable(Command::new(program).arg("--version")).await,
                "voice audio tool",
                "sudo apt-get install alsa-utils",
            );
        }
    }
    #[cfg(not(target_os = "linux"))]
    let _ = audio;
    if dexter {
        worker(
            report,
            "dexter",
            13,
            "torch transformers lerobot dexter_server vla_protocol msgpack websockets PIL",
        )
        .await;
    }
    if vlx {
        worker(
            report,
            "vlx",
            12,
            "torch transformers fla fastapi uvicorn PIL",
        )
        .await;
    }
    if dexter || vlx {
        let ok = executable(Command::new("nvidia-smi").arg("-L")).await;
        report.check(
            "nvidia-smi",
            ok,
            CheckText::availability("CUDA workers", ok).with_context("CUDA"),
            "Check local worker GPU drivers",
        );
    }
    let probes = endpoints.into_iter().map(|url| async move {
        let result = probe(&url).await;
        (url.origin().ascii_serialization(), result)
    });
    for (origin, result) in futures::future::join_all(probes).await {
        match result {
            Ok(()) => report.check(origin, true, DoctorDetailConnected, ""),
            Err(error) => report.check(
                origin,
                false,
                probe_detail(&error),
                match error {
                    ProbeFailure::Status(401 | 403) | ProbeFailure::WebSocketStatus(401 | 403) => {
                        "Check provider authentication"
                    }
                    _ => "Check the configured provider endpoint and network",
                },
            ),
        }
    }
    Ok(())
}

fn desktop_error_fix(message: &str) -> &'static str {
    if message.contains("GNOME XWayland") || message.contains("--session wayland") {
        WAYLAND_FIX
    } else {
        DISPLAY_FIX
    }
}

#[cfg(windows)]
fn is_app_container() -> Option<bool> {
    use windows_sys::Win32::{
        Foundation::CloseHandle,
        Security::{GetTokenInformation, TOKEN_QUERY, TokenIsAppContainer},
        System::Threading::{GetCurrentProcess, OpenProcessToken},
    };

    let mut token = std::ptr::null_mut();
    let mut flag = 0u32;
    let mut returned = 0;
    let size = size_of::<u32>() as u32;
    // SAFETY: TokenIsAppContainer returns a DWORD. Both output buffers live
    // through the call, and we close the owned token even if the query fails.
    unsafe {
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return None;
        }
        let ok = GetTokenInformation(
            token,
            TokenIsAppContainer,
            (&raw mut flag).cast(),
            size,
            &mut returned,
        );
        CloseHandle(token);
        (ok != 0 && returned == size).then_some(flag != 0)
    }
}

#[cfg(any(windows, test))]
fn windows_sandbox(report: &mut Report, app_container: Option<bool>) {
    let detail = match app_container {
        Some(false) => return,
        Some(true) => "This process runs in an AppContainer. Its sandbox may restrict daemon IPC.",
        None => "Could not read TokenIsAppContainer. A sandbox may restrict daemon IPC.",
    };
    report.check(
        "Windows sandbox",
        false,
        detail,
        "If IPC is denied, check the sandbox settings and use the same Windows account as the daemon",
    );
}

pub async fn run_with_options(
    config: &AppConfig,
    store: &dyn CredentialsStore,
    all_routes: bool,
    json: bool,
    hud: overlay::HudOptions,
) -> Result<(), super::Error> {
    config.validate()?;
    let locale = hud.locale;
    let mut report = Report::default();
    #[cfg(windows)]
    windows_sandbox(&mut report, is_app_container());
    let request = CaptureRequest {
        monitor_id: config.control.monitor_id.clone(),
        ..Default::default()
    };
    if let Err(e) = display(
        &mut report,
        hud,
        request,
        &config.privacy.excluded_apps,
        &config.control,
    )
    .await
    {
        let message = e.to_string();
        let fix = desktop_error_fix(&message);
        report.check(DoctorCheckDesktop, false, message, fix);
    }
    models(&mut report, config, store, all_routes).await?;
    // Recording is optional. Its availability never changes the route verdict.
    let detail = match recording::platform_backend().probe(&config.recording) {
        Ok(encoder) => CheckText::translated(&encoder, DoctorDetailAvailable).with_context(encoder),
        Err(error) => match error.code {
            RecordingErrorCode::NoFfmpeg => RecNoFfmpeg.into(),
            RecordingErrorCode::CleanUnsupported => RecCleanUnsupported.into(),
            RecordingErrorCode::PermissionDenied => TuiPermissionDenied.into(),
            _ => CheckText::translated(error.detail, DoctorDetailUnavailable),
        },
    };
    report.check(DoctorCheckRecording, true, detail, "");
    report.print(json, locale)?;
    Ok(())
}

pub async fn run(
    config: &AppConfig,
    all_routes: bool,
    auth: bool,
    json: bool,
    hud: overlay::HudOptions,
) -> Result<(), super::Error> {
    let path = deskdive::config::default_config_dir()
        .ok_or("Home directory unavailable")?
        .join("env");
    let all_routes =
        all_routes || std::env::var("DESKDIVE_DOCTOR_ALL_ROUTES").as_deref() == Ok("1");
    let store = EnvFileStore::new(path);
    if auth {
        let mut report = Report::default();
        // Never send credentials to inactive providers, even on an all-routes installation.
        for (name, provider) in selected_providers(config, false)? {
            let profile = provider.profile();
            if matches!(
                profile.adapter.as_str(),
                "disabled" | "os" | "direct" | "local" | "passthrough"
            ) {
                continue;
            }
            let realtime = matches!(
                profile.adapter.as_str(),
                "gemini-live" | "qwen-omni-realtime" | "openai-realtime"
            );
            let result = probe_routed(&provider, &store).await;
            let detail = match &result {
                Ok(probe) => format!("{name} HTTP {}", probe.status),
                Err(error) => format!("{name} {error}"),
            };
            report.check(
                CheckText::translated("routed_reachability", DoctorCheckRoutedReachability)
                    .with_context(name),
                result.is_ok(),
                detail,
                if matches!(result, Err(RoutedProbeError::Credentials)) {
                    "Check provider credentials"
                } else {
                    "Check the configured provider endpoint and network"
                },
            );
            let probe = result.ok();
            let catalog = probe.as_ref().and_then(|p| p.catalog);
            let model = probe.as_ref().map_or(ModelEvidence::Unknown, |p| p.model);
            let (authenticated, detail, detail_key) =
                match probe.as_ref().and_then(|p| p.authenticated) {
                    Some(true) => (true, "authenticated", DoctorDetailAuthenticated),
                    Some(false) => (false, "rejected", DoctorDetailRejected),
                    None if catalog == Some(true) || model == ModelEvidence::SessionAccepted => {
                        (true, "keyless", DoctorDetailKeyless)
                    }
                    None => (false, "unknown", DoctorDetailUnknown),
                };
            report.check(
                if realtime {
                    CheckText::translated("realtime_auth", DoctorCheckRealtimeAuth)
                } else {
                    CheckText::translated("http_auth", DoctorCheckHttpAuth)
                }
                .with_context(name),
                authenticated,
                CheckText::translated(format!("{name} {detail}"), detail_key).with_context(name),
                "Check provider authentication",
            );
            let (ok, detail, detail_key) = match catalog {
                Some(true) => (true, "available", DoctorDetailAvailable),
                Some(false) => (false, "unavailable", DoctorDetailUnavailable),
                None if realtime || probe.is_some() => {
                    (true, "not applicable", DoctorDetailNotApplicable)
                }
                None => (false, "unknown", DoctorDetailUnknown),
            };
            report.check(
                CheckText::translated("catalog", DoctorCheckCatalog).with_context(name),
                ok,
                CheckText::translated(format!("{name} {detail}"), detail_key).with_context(name),
                "Check the provider model catalog",
            );
            let (ok, detail, detail_key) = match model {
                ModelEvidence::Listed => (true, "listed", DoctorDetailListed),
                ModelEvidence::NotListed => (false, "not listed", DoctorDetailNotListed),
                ModelEvidence::SessionAccepted => {
                    (true, "session accepted", DoctorDetailSessionAccepted)
                }
                ModelEvidence::SessionFailed => {
                    (false, "session failed", DoctorDetailSessionFailed)
                }
                ModelEvidence::Unknown => (false, "unknown", DoctorDetailUnknown),
            };
            report.check(
                CheckText::translated("model_capability", DoctorCheckModelCapability)
                    .with_context(name),
                ok,
                CheckText::translated(format!("{name} {detail}"), detail_key).with_context(name),
                "Check the configured model",
            );
        }
        if report.0.is_empty() {
            report.check(
                CheckText::translated("realtime_auth", DoctorCheckRealtimeAuth),
                false,
                CheckText::translated("No realtime route selected", DoctorDetailMissing),
                "Select a realtime provider",
            );
        }
        report.print(json, hud.locale)?;
        return Ok(());
    }
    run_with_options(config, &store, all_routes, json, hud).await
}

#[cfg(test)]
mod tests {
    use super::{DISPLAY_FIX, Path, Url, desktop_error_fix, local, worker_python};

    #[test]
    fn raw_injection_does_not_imply_supervised_actions() {
        use super::{Capabilities, Duration, I18nCatalog, Locale, Report, input_checks};
        use deskdive::desktop::{InterventionCapability, InterventionSource};

        let catalog = I18nCatalog::new(Locale::En);
        for (raw, monitor, live, bound, capture, ready) in [
            (true, true, true, Some(100), true, true),
            (true, true, false, Some(100), true, false),
            (true, false, true, Some(100), true, false),
            (true, true, true, None, true, false),
            (true, true, true, Some(101), true, false),
            (true, true, true, Some(100), false, false),
            (false, true, true, Some(100), true, false),
        ] {
            let mut report = Report::default();
            let caps = Capabilities {
                input_injection: raw,
                physical_input_monitoring: monitor,
                intervention: bound.map(|ms| InterventionCapability {
                    source: InterventionSource::XInput2,
                    relinquishment_bound: Duration::from_millis(ms),
                }),
                capture: true,
                ..Default::default()
            };
            input_checks(&mut report, caps, live, capture, false);
            let checks = serde_json::to_value(&report.0).unwrap();
            assert_eq!(checks[0]["name"], "Input injection");
            assert_eq!(checks[0]["ok"], raw);
            assert_eq!(checks[1]["name"], "Supervised actions");
            assert_eq!(checks[1]["ok"], ready);
            assert!(
                report.0[0]
                    .detail
                    .render(catalog)
                    .contains("raw capability")
            );
            assert_eq!(report.0[1].name.render(catalog), "Supervised actions");
            assert_eq!(report.0[1].detail.render(catalog) == "ready", ready);
        }
    }

    #[test]
    fn only_a_black_xwayland_frame_fails_the_x11_image_check() {
        use super::{Report, x11_image};

        let black = image::RgbaImage::from_pixel(8, 8, image::Rgba([0, 0, 0, 255]));
        let mut drawn = black.clone();
        drawn.put_pixel(7, 7, image::Rgba([0, 0, 1, 255]));
        for (xwayland, frame, reported) in [
            (true, &black, true),
            (true, &drawn, false),
            (false, &black, false),
        ] {
            let mut report = Report::default();
            x11_image(&mut report, xwayland, frame);
            assert_eq!(report.0.len(), usize::from(reported));
            if reported {
                let check = serde_json::to_value(&report.0[0]).unwrap();
                assert_eq!(check["name"], "X11 image");
                assert_eq!(check["ok"], false);
                assert!(check["fix"].as_str().unwrap().contains("--session wayland"));
            }
        }
    }

    #[test]
    fn worker_python_uses_windows_scripts_and_unix_bin() {
        let directory = "engine/dexter/.venv";
        assert_eq!(
            worker_python(directory, true),
            Path::new(r"engine\dexter\.venv\Scripts\python.exe")
        );
        assert_eq!(
            worker_python(directory, false),
            Path::new("engine/dexter/.venv/bin/python")
        );
    }

    #[tokio::test]
    async fn missing_worker_only_installs_after_venv_creation() {
        let mut report = super::Report::default();
        super::worker(&mut report, "missing-worker", 13, "torch").await;
        let fix = report.0[0].fix.as_deref().unwrap();
        let expected = if cfg!(windows) {
            "cmd.exe /d /c \"py -3.13 -m venv engine/missing-worker/.venv && \
             engine\\missing-worker\\.venv\\Scripts\\python.exe -m pip install -r engine/missing-worker/requirements.txt\""
        } else {
            "python3.13 -m venv engine/missing-worker/.venv && \
             engine/missing-worker/.venv/bin/python -m pip install -r engine/missing-worker/requirements.txt"
        };
        assert_eq!(fix, expected);
    }

    #[test]
    fn only_loopback_endpoints_can_require_local_workers() {
        for (endpoint, expected) in [
            ("ws://localhost:8765/ws", true),
            ("http://127.0.0.1:8000", true),
            ("http://[::1]:8000", true),
            ("wss://dexter.example.org/ws", false),
            ("http://192.168.1.2:8000", false),
        ] {
            assert_eq!(
                local(&Url::parse(endpoint).unwrap()),
                expected,
                "{endpoint}"
            );
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_working_display_or_wayland_selection_takes_precedence_over_x0() {
        use super::{Outcome, X11SocketEvidence, x11_diagnostic};
        use deskdive::session::{Control, How, Session};

        for (session, how) in [
            (
                Session::X11,
                How::Detected("DISPLAY=:7 is reachable".into()),
            ),
            (Session::Wayland, How::Requested("--session")),
        ] {
            let ready = Outcome::Ready {
                session,
                how,
                control: Control {
                    backend: session,
                    note: None,
                },
            };
            let evidence = X11SocketEvidence {
                read_only_mount: Some(true),
                local_x0: true,
            };
            assert!(x11_diagnostic(ready, evidence).is_none());
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn missing_and_unreachable_displays_offer_only_local_recovery() {
        use super::{Outcome, X11SocketEvidence, x11_diagnostic};

        let local = "DISPLAY=:0 deskdive doctor --session x11";
        let headless = "deskdive run --headless --text-only";
        for (read_only_mount, local_x0, expected) in [
            (Some(true), true, local),
            (Some(false), true, local),
            (None, true, local),
            // Missing entries, regular files and symlinks all give local_x0 = false.
            (Some(true), false, headless),
            (Some(false), false, "xvfb-run -a deskdive doctor"),
            (None, false, headless),
        ] {
            for outcome in [
                Outcome::Headless,
                Outcome::Unreachable {
                    reason: "DISPLAY=:7 did not answer".into(),
                },
            ] {
                let evidence = X11SocketEvidence {
                    read_only_mount,
                    local_x0,
                };
                let (detail, fix) = x11_diagnostic(outcome, evidence).unwrap();
                let detail = detail.english;
                assert_eq!(fix, expected, "{detail}");
                assert!(!fix.contains("-listen tcp") && !detail.contains("-listen tcp"));
                assert_eq!(detail.contains("read-only"), read_only_mount == Some(true));
                assert_eq!(
                    detail.contains("Could not determine"),
                    read_only_mount.is_none()
                );
                assert_eq!(
                    detail.contains("refused") && detail.contains("access settings"),
                    local_x0
                );
            }
        }
    }

    #[test]
    fn windows_sandbox_distinguishes_confirmed_and_unknown_token_state() {
        use super::{Report, windows_sandbox};

        let mut report = Report::default();
        windows_sandbox(&mut report, Some(false));
        assert!(report.0.is_empty());
        for (state, expected) in [
            (Some(true), "This process runs in an AppContainer"),
            (None, "Could not read TokenIsAppContainer"),
        ] {
            let mut report = Report::default();
            windows_sandbox(&mut report, state);
            let check = serde_json::to_value(&report.0[0]).unwrap();
            assert_eq!(check["name"], "Windows sandbox");
            assert_eq!(check["ok"], false);
            let detail = check["detail"].as_str().unwrap();
            assert!(detail.starts_with(expected) && detail.contains("may restrict"));
            assert!(check["fix"].as_str().unwrap().contains("If IPC is denied"));
        }
    }

    #[cfg(all(target_os = "linux", feature = "wayland"))]
    #[test]
    fn remote_desktop_distinguishes_zero_unknown_bits_and_unavailable_metadata() {
        use super::{I18nCatalog, Locale, Report, remote_desktop};

        let catalog = I18nCatalog::new(Locale::ZhCn);
        for (types, english, localized) in [
            (
                Some(0),
                "advertised devices: 0x0 (passive query only)",
                "报告的设备类型 0x0（仅只读查询）",
            ),
            (
                Some(12),
                "advertised devices: TOUCHSCREEN, 0x8 (passive query only)",
                "报告的设备类型 TOUCHSCREEN, 0x8（仅只读查询）",
            ),
            (None, "unavailable", "不可用"),
        ] {
            let mut report = Report::default();
            remote_desktop(&mut report, types);
            let [check] = report.0.as_slice() else {
                panic!("expected one metadata check")
            };
            assert_eq!(check.name.render(catalog), "远程桌面设备查询");
            assert_eq!(check.detail.render(catalog), localized);
            let json = serde_json::to_value(check).unwrap();
            assert_eq!(json["name"], "Remote desktop devices");
            assert_eq!(json["detail"], english);
            assert_eq!(json["ok"], types.is_some());
        }
    }

    #[cfg(all(target_os = "linux", feature = "wayland"))]
    #[test]
    fn wayland_input_monitor_skips_probe_when_disabled_and_reports_readiness() {
        use super::{Report, io, wayland_input_monitor};

        let mut report = Report::default();
        wayland_input_monitor(&mut report, false, || {
            panic!("disabled wayland_monitor must not touch /dev/input")
        });
        let [disabled] = report.0.as_slice() else {
            panic!("expected one check")
        };
        let json = serde_json::to_value(disabled).unwrap();
        assert_eq!(json["name"], "Wayland input monitor");
        assert_eq!(json["ok"], false);
        assert!(
            json["detail"]
                .as_str()
                .unwrap()
                .contains("wayland_monitor = true")
        );
        assert!(
            json["fix"]
                .as_str()
                .unwrap()
                .contains("wayland_monitor = true")
        );

        let mut report = Report::default();
        wayland_input_monitor(&mut report, true, || Ok(0));
        assert!(!report.0[0].ok);

        for (count, expected_word) in [
            (1, "1 readable evdev device "),
            (8, "8 readable evdev devices "),
        ] {
            let mut report = Report::default();
            wayland_input_monitor(&mut report, true, || Ok(count));
            let json = serde_json::to_value(&report.0[0]).unwrap();
            assert_eq!(json["ok"], true);
            assert!(json["detail"].as_str().unwrap().contains(expected_word));
            assert!(json["fix"].is_null());
        }

        let mut report = Report::default();
        wayland_input_monitor(&mut report, true, || {
            Err(io::Error::from(io::ErrorKind::PermissionDenied))
        });
        let json = serde_json::to_value(&report.0[0]).unwrap();
        assert_eq!(json["ok"], false);
        assert!(
            json["detail"]
                .as_str()
                .unwrap()
                .starts_with("Wayland evdev:")
        );
        assert!(json["fix"].as_str().unwrap().contains("input group"));

        let mut report = Report::default();
        wayland_input_monitor(&mut report, true, || {
            Err(io::Error::other("no verified evdev Escape key"))
        });
        let json = serde_json::to_value(&report.0[0]).unwrap();
        assert_eq!(json["ok"], false);
        assert!(
            json["detail"]
                .as_str()
                .unwrap()
                .contains("no verified evdev Escape key")
        );
        assert!(
            json["fix"]
                .as_str()
                .unwrap()
                .contains("wayland_monitor = false")
        );
    }

    #[cfg(all(target_os = "linux", feature = "wayland"))]
    #[test]
    fn wayland_input_reports_protocols_windows_and_opt_in_separately() {
        use super::{Report, WaylandInput, wayland_input};
        use deskdive::config::ControlSettings;

        let both = Some((true, true));
        for (protocols, window_checks, opted_in, monitor, injection) in [
            (both, Some(true), true, true, true),
            (both, Some(true), true, false, false),
            (both, Some(true), false, true, false),
            (both, None, true, true, false),
            (both, Some(false), true, true, false),
            (Some((false, true)), Some(true), true, true, false),
            (Some((true, false)), Some(true), true, true, false),
            (None, None, true, true, false),
        ] {
            let mut report = Report::default();
            let control = ControlSettings {
                wayland_input: opted_in,
                wayland_monitor: monitor,
                ..Default::default()
            };
            let input = WaylandInput {
                protocols,
                window_checks,
                releases_keys: Some(true),
            };
            wayland_input(&mut report, &control, input);
            let checks = serde_json::to_value(&report.0).unwrap();
            for (i, name, ok) in [
                (0, "Wayland virtual pointer", protocols.is_some_and(|p| p.0)),
                (
                    1,
                    "Wayland virtual keyboard",
                    protocols.is_some_and(|p| p.1),
                ),
                (2, "Wayland window checks", window_checks == Some(true)),
                (3, "Input injection", injection),
                // Doctor never starts the monitor, so it cannot claim this.
                (4, "Supervised actions", false),
            ] {
                assert_eq!(checks[i]["name"], name);
                assert_eq!(checks[i]["ok"], ok, "{name}: {checks}");
            }
            let off = checks[3]["detail"].as_str().unwrap().contains("is off");
            let offered = protocols == both && window_checks == Some(true);
            assert_eq!(off, offered && !injection);
        }
    }

    #[cfg(all(target_os = "linux", feature = "wayland"))]
    #[test]
    fn stuck_keys_are_mentioned_only_with_input_on_and_the_setting_off() {
        use super::{Report, WaylandInput, wayland_input};
        for (on, releases_keys, reported) in [
            (true, Some(false), true),
            (true, Some(true), false),
            (true, None, false),
            (false, Some(false), false),
        ] {
            let mut report = Report::default();
            let control = deskdive::config::ControlSettings {
                wayland_input: on,
                wayland_monitor: on,
                ..Default::default()
            };
            let input = WaylandInput {
                releases_keys,
                ..Default::default()
            };
            wayland_input(&mut report, &control, input);
            let checks = serde_json::to_string(&report.0).unwrap();
            assert_eq!(checks.contains("release_pressed_on_close"), reported);
        }
    }

    #[cfg(all(target_os = "linux", feature = "wayland"))]
    #[test]
    fn bluetooth_devices_are_mentioned_only_while_monitoring() {
        use super::{Report, wayland_bluetooth};
        for (enabled, devices, reported) in [(true, 1, true), (true, 0, false), (false, 1, false)] {
            let mut report = Report::default();
            wayland_bluetooth(&mut report, enabled, devices);
            assert_eq!(report.0.len(), usize::from(reported));
        }
    }

    #[test]
    fn gnome_masked_root_error_avoids_xvfb_suggestion() {
        for reason in [
            "GNOME XWayland returned a blank desktop.",
            "Use --session wayland for capture.",
        ] {
            let fix = desktop_error_fix(reason);
            assert!(fix.contains("--session wayland"));
            assert!(!fix.contains("xvfb-run") && !fix.contains("-listen tcp"));
        }
        assert_eq!(desktop_error_fix("display vanished"), DISPLAY_FIX);
    }
}
