# Linux Wayland and X11 Guide

On Linux, DeskDive detects your display server automatically and verifies that it answers, so a Wayland desktop that also exposes XWayland is recognized accurately. Run `deskdive doctor --json` to inspect the active backend and fix commands.

## Wayland is built into official Linux releases

Official Linux release archives (`x86_64-unknown-linux-gnu` and `aarch64-unknown-linux-gnu`, `GLIBC 2.39` baseline on Ubuntu 24.04) are compiled with `--features wayland`. When building from source, pass the feature flag explicitly:

```sh
cargo install --locked --features wayland --git https://github.com/lymvista/DeskDive
```

If you build with `--no-default-features` (without `tray` or `wayland`), zero `zbus` / D-Bus crates are linked in.

## Session selection

In ambiguous cases (such as nested compositors), an interactive terminal asks once and remembers your choice. In non-interactive contexts (pipes or `deskdive mcp`), DeskDive follows the declared session automatically.

```sh
deskdive run --session wayland                  # choose explicitly (also: --session x11)
DESKDIVE_SESSION=x11 deskdive run               # override from environment
deskdive run --forget-session                   # clear a remembered choice
deskdive mcp --print-config --session wayland   # keep --session in the printed MCP command
```

### WSL2, WSLg and read-only containers

Keep a working `DISPLAY` or an explicit `--session wayland`. A read-only `/tmp/.X11-unix` can still serve an existing socket. If display detection fails and `X0` is a socket there, try `DISPLAY=:0 deskdive doctor --session x11`. Check session access if the connection is refused. `doctor` never starts an X server.

Without a usable display, `deskdive run --headless --text-only` supports conversation. A connected display can still be captured and controlled with those flags. See [recipe E](./configuration.md#e-wsl2-wslg-and-read-only-containers) for an isolated `xvfb-run -a` diagnostic on writable Linux.

## Display-scoped runtime

Select the session before startup. On local X11, `:7`, `:7.1` and `unix/:07.1` share the account's `run/x11-7` socket, log directory and exclusive server lock. The screen suffix still selects the screen for capture and input. Different local servers can operate independently. A global Owner excludes every server. Native Wayland, ambiguous sessions and nonlocal display addresses use the account-wide runtime. Redirecting `HOME` does not create another claim.

```sh
DISPLAY=:7 deskdive daemon start --session x11
DISPLAY=:7 deskdive daemon status --session x11 --json
DISPLAY=:7 deskdive daemon stop --session x11
```

Use the same display for the daemon and clients. Settings, credentials and memory stay shared. On X11 a recording needs a positive HUD acknowledgement that the private speech line was removed before the first frame. It stays hidden through stop.

In `doctor --json`, raw input injection and supervised action readiness are separate checks. Supervised actions also need a live physical monitor, bounded takeover and successful capture. Native Wayland reports guarded workflows unavailable. A readable input device alone cannot establish foreground window ownership.

## Capture and local confirmation

GNOME and COSMIC use the ScreenCast portal. Select a screen when prompted. A nested Sway or Hyprland session uses `grim` even if it inherits the parent desktop name. Automated tests cover COSMIC detection. Capture with a live COSMIC portal still needs verification.

Portal capture uses PipeWire and GStreamer. A helper reads raw frames through `appsink`. If the required libraries or format are unavailable, DeskDive can use `gst-launch-1.0` with `videorate` and `pngenc` without asking you to select a screen again. Both paths need `pipewiresrc` and `videoconvert`. A denied request ends capture.

On X11, DeskDive uses XRender for downscaling and MIT-SHM for pixel transfers when available. If scaling fails, DeskDive resizes the same source on the CPU.

For X11 review, wait 250 ms after the card appears, then click Confirm or Run. The press and release must come from the same physical device and land on the same button. Stop and Cancel act on press. Xvfb tests cover event ordering and rejection of synthetic clicks. Physical input still needs verification on hardware.

## Compositor matrix (`v0.5.0`)

Verified offline in container sessions invoked explicitly with `--session wayland`:

| Compositor | Screen capture & HUD | `daemon status --json` highlights | Honest boundary |
| --- | --- | --- | --- |
| **KDE Plasma (KWin 5.27.11)** | `org.kde.KWin.ScreenShot2` (`spectacle` fallback), `wlr-layer-shell` Pill/Popover and `StatusNotifierWatcher` tray | `protocol_version: 2`, `hud_visible: true`, `confirmation_available: false`, `hold: "free"` | Capture only. Input injection reports `ok: false` even with a visible HUD. |
| **Sway 1.10.1 (wlroots)** | `grim` capture (`HEADLESS-1`); `wlr-layer-shell` Pill rendered cleanly below the top bar | `hud_visible: true`, `confirmation_available: false`, clean foreground `daemon run` stop | Capture-only; Alpine container required host `/usr/share/fonts` for `cosmic-text` |
| **GNOME Shell 46.0** | `xdg-desktop-portal` ScreenCast (opened lazily when capture is requested) | `protocol_version: 2`, `hud_visible: false`, `confirmation_available: false` | No `wlr-layer-shell` overlay on GNOME; input injection `ok: false`; Frame Tap sharing is not available when `hud_visible` is `false` |
| **Hyprland (wlroots)** | `grim` with output geometry, focused-window metadata and [window checks](#hyprland-window-checks) from Hyprland's request socket (read-only) | `wlr-layer-shell` | Capture-only by default, with opt-in [mouse and keyboard input](#hyprland-mouse-and-keyboard-input). X11 capture goes through XWayland, which cannot see native Wayland windows, so the frame is black unless an X11 app is visible. `deskdive doctor` reports a black frame as a failed `X11 image` check. Nested llvmpipe container lacks a usable output; physical-GPU reports welcome |

On Linux without `ffmpeg` on `PATH`, `deskdive record start --json` returns `error: "no_ffmpeg"` with an explicit install hint.

## App-exclusion coverage, AT-SPI2, and Hold disclosure

- On X11 and Wayland, optional semantic snapshots (`snapshot` and `focused_entry`) use an in-process bounded async `zbus` AT-SPI2 client (compiled out only when neither `tray` nor `wayland` features are enabled).
- On X11 use the exact `WM_CLASS` for [window rules](./configuration.md#policy-rules-in-toml-v1) and the desktop ID for `launch_app`. `[privacy] excluded_apps` checks identity before semantic reads and publication, across the full source before cropping.
- **Native Wayland fails closed with a nonempty exclusion list when it cannot verify every window in the source.** Focused-window metadata alone is insufficient. DeskDive can refuse the configuration before opening a portal. Changing review policy or choosing a smaller crop cannot supply missing coverage.
- Wayland reports Hold and clean-exclusion capabilities honestly per compositor, refusing gestures or frame sharing whenever exclusion or hold-release safety cannot be proven.

## Opt-in ScreenCast restore token and evdev monitoring

- `[control] wayland_restore_token = true` (default `false`) stores only the ScreenCast selection token in private user storage so repeated captures can skip re-selecting the screen. Turning it off performs zero token file I/O. Restoring a selection grants zero input or approval authority.
- `[control] wayland_monitor = true` (default `false`) enables opt-in read-only evdev monitoring for physical interruption detection and deduplication. Without verified hardware `/dev/input/event*` monitoring on a live native compositor, Wayland stays strictly capture-only.
- `[control] wayland_input = true` (default `false`) enables [mouse and keyboard input on Hyprland](#hyprland-mouse-and-keyboard-input) together with `wayland_monitor`. With the portal it enables opt-in RemoteDesktop input experiments; hold-release and confirmation stay gated unless the compositor verifies both input injection and physical origin.

## Hyprland window checks

Before an action, DeskDive asks Hyprland whether the intended window still has focus and is the one under the target point. The query is read-only and sends no input.

A window is identified by its address, process and `stableId`, or the process start time on versions without `stableId`. DeskDive refuses the action when the answer is late, incomplete or ambiguous, for example with two floating windows under the point, a locked screen, or a window that spans two monitors.

Hyprland does not report which part of a layer-shell surface takes input. Any layer above the windows therefore blocks clicks in its whole area, and blocks typing unless it sits in the space reserved for a bar. A notification layer that is always present blocks its area even when it is empty. On Omarchy, ignore it with:

```toml
[control]
wayland_passthrough_layers = ["omarchy-notifications"]
```

Trade-off: a notification that appears just before a click could receive that click. Names must match exactly. DeskDive's own HUD cannot be listed.

Known limits:

- Bars and other layers are not windows and cannot be clicked.
- Menus that extend outside their window are not listed, so the check can name the window behind them.
- A bar, an ignored layer or a layer below the windows that takes keyboard focus is not detected.
- With `general:resize_on_border` enabled, a click in the rounded corner of a window can start a resize. Points in the border area around a floating window are refused.

## Hyprland mouse and keyboard input

DeskDive can move, click, drag, scroll, type and press shortcuts in native Wayland windows on Hyprland. It is off by default and needs both settings:

```toml
[control]
wayland_input = true
wayland_monitor = true
```

It uses `zwlr_virtual_pointer_v1` and `zwp_virtual_keyboard_v1`, and works only while the evdev monitor can read a physical keyboard under `/dev/input/event*`. If either setting, a protocol, Hyprland's request socket or device access is missing, DeskDive stays capture-only. `deskdive doctor` reports the protocols, the window checks and the monitor on separate lines.

- After every move DeskDive reads the cursor position back. If it is more than one logical pixel off, the action stops and nothing is pressed.
- The target window is checked again before every typed character.
- Shortcuts and ASCII text always use a US layout, whatever your own layout is. Other characters use a second virtual keyboard.
- Physical input pauses DeskDive and releases every button and key. Losing the monitor does the same and blocks further input.
- If DeskDive crashes or is killed during a drag, Hyprland 0.57.2 releases the button when the connection closes. The drag then ends where the pointer is.
- **Keys are different.** If DeskDive is killed while a key is down, Hyprland by default keeps it down, and the application repeats it until you press another key. To prevent this, turn on `input:virtualkeyboard:release_pressed_on_close` in your Hyprland config. DeskDive never changes that file. `deskdive doctor` shows a warning while it is off.

Limits:

- **Bluetooth mice and keyboards are not monitored.** Using one does not pause DeskDive, because the kernel shows it under a path that other programs can also create devices in. Take over with a built-in or USB device. `deskdive doctor` warns when a Bluetooth device is connected.
- **Password fields are not detected.** Wayland gives DeskDive no evidence about the focused field, so it cannot tell a password field from any other. Set `[policy] require_verified_non_protected_entry = true` to refuse all typing without that evidence.
- Most emoji and other characters above U+FFFF are refused before anything is typed. Chromium would turn them into other characters.
- Line breaks and tabs inside text are refused. They need their own key actions.
- Characters outside ASCII cannot be part of a shortcut.
- Applications can see which of these characters were typed recently, but not where, because Hyprland shares the keymap of the active keyboard with them.
- On Omarchy, typing needs `omarchy-notifications` in [`wayland_passthrough_layers`](#hyprland-window-checks).
- Touchpad movement does not pause DeskDive. A physical touchpad click does.
- Hold and Confirm are unavailable. Actions that need a review stay blocked.
- Other compositors that offer the protocols stay capture-only, because DeskDive cannot check the target window there.

## KDE Plasma registration

Run `deskdive register` once (or `deskdive register --overwrite` to update an existing entry while keeping unrelated keys) so KWin authorizes `ScreenShot2` in `~/.local/share/applications/deskdive.desktop`. `deskdive doctor` checks whether the entry is present without modifying it.

## Native Wayland input and confirmation

Native Wayland supports capture only, except for opt-in [mouse and keyboard input on Hyprland](#hyprland-mouse-and-keyboard-input). A visible pill, ScreenCast consent, evdev monitoring or [Unattended review](./cli-and-tui.md#choosing-review-at-owner-startup) cannot enable native input elsewhere or trusted Confirm anywhere. Physical takeover timing (`t2 - t0 <= 100 ms`) still needs per-compositor hardware verification. The container tests had no `/dev/input/event*` devices.

Use `--session wayland` to test native behavior when both backends are reachable. With XWayland, `--session x11` selects the X11 backend. Interactive confirmation and AT-SPI2 reads depend on live X11 capabilities and window identity. This grants no authority over native Wayland windows.

Note: on Hide-only X11 environments without a compositor, `frame_tap` availability may differ between capability status and the native non-Hide exclusion check performed by the live sharing path.
