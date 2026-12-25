# CLI, TUI Console, MCP, and Foreground Agent Guide

DeskDive `v0.5.0` provides an interactive terminal console (`deskdive ui`), scriptable CLI subcommands (including `events --jsonl` and `--json`), native MCP integration, and foreground agent sessions.

## 1. Terminal console (`deskdive ui`)

Run `deskdive ui` in any terminal (local or over SSH):

- **First-run wizard** (when no `deskdive.toml` exists yet):
  1. Choose interface language (auto-selects from your system locale across 8 languages: `en`, `zh-cn`, `ja`, `ko`, `es`, `pt-br`, `ru`, `de`).
  2. Pick a model provider preset or skip configuration for now.
  3. Choose execution mode (`Standard`, `Confirm all`, `Dry run` or `Guide`) and pacing.
- **Four console views** (switch with `1`-`4` or `Tab`, exit with `q`):
  - **`1 Live`**: Resident daemon status, `[s] Start daemon`, typed pause reason when paused, active route, execution defaults, local recording toggle (`v`), transient path-free still-export notices, and most recent run.
  - **`2 Models`**: Manage named providers, assign the 5 roles (`Brain`, `Decide`, `Motor`, `Verify`, `Speech`), set credentials, and test reachability. When a shared provider omits a provider-level `model`, the detail pane displays `Model override`.
  - **`3 Activity`**: Recent 7-day execution history (`u` opens usage and estimated cost).
  - **`4 System`**: Persistent preferences (8 locales, desktop HUD style/anchor/skin, execution mode, pacing, recording settings), memory browser (`g`), diagnostics (`h`), and session reset (`x`).

The console shows the effective review policy, app scope and strict entry setting in a read-only summary, with the config path and a restart hint. Edit the [policy lists](./configuration.md#policy-rules-in-toml-v1) in a separate text editor. The TUI has no embedded TOML editor. An attached console can tighten execution mode but cannot relax review or provide a trusted local Resume.

On narrow terminals (including 79 columns), the layout switches to a single-column view with compact tabs and printable ASCII fallbacks for Windows Console compatibility.

[DeskDive v0.5 terminal console Models view](../assets/deskdive-tui-models.png)

## 2. Full CLI reference

Most commands accept `--json` for machine-readable output (always English), plus global flags: `--config <TOML>`, `--log <SPEC>`, `--log-format <text|jsonl>`, `--log-file <PATH>`, `--locale`, `--hud-style`, `--hud-anchor`, `--hud-scale`, `--hud-top-offset`, `--hud auto`, `--hud-monitor <ID>`, `--skin`, and on Linux `--session <wayland|x11>` / `--forget-session`.

| Group | Commands | Purpose |
| --- | --- | --- |
| **Console & interactive** | `deskdive ui`<br>`deskdive run [--prompt TEXT] [--text-only] [--headless] [--review-policy POLICY] [--dev] [--transcript]` | Open the terminal console or start a direct voice/text session. `--dev` writes redacted model diagnostics to `stderr`. Both diagnostic flags require a standalone session and conflict with `--json`. |
| **Daemon, session & recording** | `deskdive daemon start\|stop\|status\|run\|logs`<br>`deskdive session status\|pause\|resume\|stop\|reset`<br>`deskdive record start\|status\|stop` | Manage the single-writer background service, read bounded rotated operational logs (`daemon logs`), inspect or control the live session (including `confirmation_unavailable`, `hold`, `frame_tap`, `hud_visible`, and `error_pause` fields), or toggle default-off local screen recording. |
| **Events** | `deskdive events --jsonl [--after N]` | Read a one-shot cursor batch of Schema `1` read-only `SessionFact` JSON lines from the daemon ring buffer after sequence `N` (requires `[session_events] enabled = true`). |
| **Config & models** | `deskdive config show\|migrate`<br>`deskdive provider list\|add\|edit\|remove\|route\|test`<br>`deskdive credential list\|set\|remove` | Inspect/migrate `deskdive.toml`, wire named providers to roles, test reachability without leaking secrets, and store keys privately via stdin. |
| **Host integration & MCP** | `deskdive connect <claude-code\|codex\|opencode\|cursor\|antigravity\|github-copilot>`<br>`deskdive disconnect <host>`<br>`deskdive mcp [--headless] [--review-policy POLICY] [--print-config]` | Register or remove DeskDive in coding agent configs, or serve the 6 desktop tools over JSON-RPC stdio. For DeepSeek Harness, use the [manual DSH recipes](#dsh-official-manual-recipes). |
| **Memory & diagnostics** | `deskdive memory list\|add\|forget\|edit\|reload`<br>`deskdive self-check`<br>`deskdive doctor [--all-routes] [--auth]` | Manage private persistent memory, verify local capture/HUD/input monitoring, and check environment health. |
| **Local audio** | `deskdive doctor --list-microphones`<br>`deskdive doctor --test-microphone [DEVICE]` | List input IDs or measure the selected input locally. |
| **Records & benchmarks** | `deskdive usage [--days N]`<br>`deskdive history [--days N]`<br>`deskdive bench --output <DIR> [--gui]`<br>`deskdive register [--overwrite]` | Summarize token usage and cost, list recorded runs, benchmark capture/models, or register KWin Wayland desktop authorization. |

For management commands with `--json`, invalid arguments produce a single English error object on stdout and exit code `2`. The error omits argument values. Help and version requests still exit with code `0`. MCP reserves stdout for JSON-RPC. Invalid MCP arguments send a redacted diagnostic to stderr even when an invalid global option precedes `mcp`.

### Choosing review at Owner startup

Pass `--review-policy <standard|reduced|unattended>` to the process that will own the desktop. Pick the invocation that matches how you start DeskDive.

| Invocation | Effect |
| --- | --- |
| `deskdive run --review-policy standard` | Start an attended standalone session with the default prompts. |
| `deskdive daemon run --review-policy reduced` | Start the foreground daemon with fewer editing prompts. |
| `deskdive daemon start --review-policy standard` | Start the background daemon. The launcher forwards the flag only when you supply it explicitly. |
| `deskdive mcp --review-policy standard` | Set the policy when this stdio server starts a standalone Owner. |

An attached `run` or `mcp` uses the running daemon's policy. If prompted to set review at Owner start, restart that daemon locally with the desired choice. `deskdive mcp --print-config` refuses `--review-policy unattended`. Generated registrations do not enable it.

Reduced can also come from a [trusted user configuration](./configuration.md#choosing-review-at-startup). Unattended requires `--review-policy unattended` or an interactive local TUI startup choice. Requesting Unattended through TOML alone fails startup. In a [trusted sandbox](./configuration.md#b-trusted-local-sandbox), verify app scope and strict entry before sending work. Explicit reviews still need a physical click on the Owner's HUD.

After a pause, takeover or loss of the input monitor, Unattended switches to Standard. Resume with a verified physical HUD click or `/resume` in the Owner's interactive console. If neither exists, restart the Owner locally. Attached `deskdive session resume`, reset and reconnect cannot clear that restriction or a [credential handoff](./configuration.md#d-manual-credential-handoff).

See [recipes A to G](./configuration.md#operational-recipes) for attended development, app exclusions, WSLg, Windows IPC and isolated LAN use.

### Voice diagnostics

Use `deskdive doctor --list-microphones` to find an input ID. Run `deskdive doctor --test-microphone` to test the configured microphone or system default, or add an ID to override it for this test. The report includes the device, sample rate, packet count, peak and status. A `silent` input delivers packets with zero amplitude. `no_packets` and `stalled` indicate missing or interrupted delivery. Both commands run locally without contacting models, uploading audio, saving recordings or starting an audio tap.

Run `deskdive run --headless --transcript` to check what the recognizer heard. The optional `--transcript` flag also works with the HUD. It prints speech text to `stderr` as `Draft`, `Final` and `Ignored` with a reason. For example, `not_addressed` can indicate a missed wake word, while `check_failed` and `check_timed_out` identify problems checking who was addressed. A new command can supersede a pending check.

The transcript is off by default. It can display private speech, so take care when redirecting `stderr`. Output is bounded and may drop lines if the reader falls behind. DeskDive keeps these diagnostic entries out of logs, history, IPC, MCP and session events.

The HUD has a separate opt-in setting, `[ui] voice_transcript = true`. A listening indicator covers ambiguous speech. A classified command can appear briefly. Dictation, typed text and agent output stay out of this line. A recording that can see the line must wait for the HUD to clear it.

### Route diagnostics

By default, `deskdive doctor` checks active endpoints directly without sending credentials. Use `deskdive doctor --auth` to test active routes with their configured credentials, proxy settings, `NO_PROXY` and trusted certificates. If a routed request fails, DeskDive reports the failure without retrying directly.

On Linux, `Input injection` reports the raw backend capability. Check `Supervised actions` for live input monitoring, capture and a verified takeover bound of at most 100 ms. A successful injection probe alone cannot authorize control.

The report separates reachability, HTTP or realtime authentication, catalog availability and model capability. A catalog listing shows that the provider advertises the model. Realtime session acceptance requires a protocol acknowledgement. JSON uses stable English names including `realtime_auth`.

### Host config BOM handling (`deskdive connect`)

`deskdive connect` uses a compiled descriptor table covering standard JSON hosts, GitHub Copilot CLI JSON, OpenCode JSON, and Codex TOML. When Windows PowerShell or other editors write JSON configuration files with a leading UTF-8 BOM (`EF BB BF`), DeskDive parses the file cleanly, updates only its own entry via atomic replacement, and preserves the original BOM header on disk.

> **GitHub Copilot CLI**: `deskdive connect github-copilot` (alias `copilot`) writes `mcpServers.deskdive` as `{"type":"local","command":"<absolute path>","args":["mcp"],"tools":["*"]}` to the user-level `~/.copilot/mcp-config.json`. If `COPILOT_HOME` is set it must be an absolute directory (blank is treated as unset, relative paths are rejected) and the file moves to `$COPILOT_HOME/mcp-config.json`. `--host-config <PATH>` overrides both. `deskdive disconnect github-copilot` removes only that exact entry; a customized `tools`, `env`, or `args` is left untouched. VS Code workspace config (`.vscode/mcp.json`) is not covered.

> **Codex on Linux**: Codex does not pass display variables to MCP servers by default, so `deskdive connect codex` also writes `env_vars` with the names DeskDive needs (`WAYLAND_DISPLAY`, `DISPLAY`, `XDG_RUNTIME_DIR` and similar, never their values). Without them DeskDive starts with no display, and `session_status` reports `observe` and `act` as `false`. To fix an entry written by an earlier version, run `deskdive connect codex` again: it adds the list and reports `updated`. Entries you customized are left untouched.

### `--hud auto` and `--hud-monitor`

- `--hud auto` tries to create an overlay. If the overlay is unavailable, the Owner can continue with `hud_visible: false` and `confirmation_available: false`. A missing display has [separate limits](./configuration.md#runtime-matrix).
- `--hud-monitor <ID>` pins HUD rendering to a specific display independently of the display being observed, overriding `[ui] hud_monitor` for that command.
- `deskdive mcp --print-config` preserves `--session`, `--hud-monitor`, and `--hud auto` flags in the printed command.

### Common CLI examples

```sh
# Check host readiness in JSON
deskdive doctor --json

# Read a one-shot cursor batch of Schema 1 session facts starting from sequence 0
deskdive events --jsonl --after 0

# Add an OpenAI-compatible provider (explicit --model required) and route brain to it
deskdive provider add local_vllm --kind openai-compat --endpoint http://127.0.0.1:8000/v1 --model my-model
deskdive provider route brain local_vllm

# Store a secret via stdin without placing it in shell argv
printf '%s\n' "$MY_API_KEY" | deskdive credential set work --stdin

# Register DeskDive inside a coding agent host (preserves UTF-8 BOM if present)
deskdive connect opencode

# Preview v0.3 -> v0.4/v0.5 config migration before applying
deskdive config migrate --preview
```

## 3. Compact status and refusal output

In `deskdive daemon status --json`, look for `status.instance.protocol_version` (`2`) and `status.session.supervision`. The latter reports `hud_visible`, `confirmation_available`, `frame_tap`, `hold` (`free` when idle) and `surface` (`native`, `external_capture` or `external_control`).

The optional [`review` object](./host-protocol.md#review-status-in-ipc-v2) there shows `review_policy`, `app_scope`, `require_verified_non_protected_entry`, `local_resume_required` and `handoff_ready`. A missing object means unknown. Check again after an interruption. `hud_visible` alone does not imply `confirmation_available`.

When an action requires local approval while trusted confirmation is unavailable, DeskDive fails closed with `confirmation_unavailable` rather than waiting indefinitely or weakening local review. Policy denials and evaluator reviews report typed reasons (`PolicyReason` / `ReviewSource` / `ReviewReason`). Note that while structured status JSON preserves `source` and `reason` verbatim, compact HUD/TUI badges may render generic reviewing text during active escalation.

## 4. Foreground agent sessions

Configure an installed agent in [the settings file](./configuration.md#foreground-destination-and-local-aliases). In the Live view, press `t` to choose the local Brain or a configured profile and `e` to enter a prompt. Wait for the Owner to confirm the selection. The HUD also lets you switch between the local Brain and the selected agent. Changes apply to this session while idle. Use `routing.prompt_target` to set the startup destination.

```sh
deskdive run --text-only --prompt "Summarize the current workspace"
```

One agent runs at a time. It receives the prompt and can use its own tools and account permissions. DeskDive supervises actions that pass through DeskDive. A desktop-enabled agent must attach to the existing Owner. An attachment failure ends the request. A permission request from an ACP agent is declined. Use Stop to interrupt the active session.

The initiating console can read its final response. Status omits the prompt, tool stream and reply text. Session reset clears continuation state. Use a fresh prompt after changing profiles.

### Operational logging flags

Start and query a daemon on the same [display server](./wayland.md#display-scoped-runtime). Bare log filenames follow that server. Use `--log <SPEC>` (for example `warn,control=debug`), `--log-format text|jsonl`, and `--log-file <PATH>` to control operational logs. `deskdive daemon logs` reads the bounded rotated log without opening a writer lock. Management and interactive client commands (`ui`, `daemon stop`, `daemon status`, `session`, `record`, and `mcp`) default to `stderr` unless `--log-file` is passed explicitly, so they do not seize the daemon's configured log lock, and `daemon stop` falls back to `stderr` if opening a requested log file fails.

## 5. MCP desktop tools (`deskdive mcp`)

DeskDive keeps the 6-tool MCP surface while enforcing `ExternalHost` registration, `ObservationViewport`, idempotency, and capability negotiation underneath (see [`host-protocol.md`](./host-protocol.md)):

| Tool | Purpose |
| --- | --- |
| `desktop_observe` | Capture a clean HUD-excluded observation (`monitor_id`, `roi`, `max_size`, or semantic-only `include_image = false` where supported; image selectors are rejected when `include_image = false`). |
| `desktop_act` | Submit one `action`, `update` or [guarded workflow](./host-protocol.md#guarded-desktop-workflows). `client_managed` is limited to point moves, clicks and scrolls. `return_observation` also supports drags, text, keys and actuating sequences on capable hosts. |
| `overlay_annotate` | Draw click-through Guide-mode highlights (`circle`, `box`, `arrow`, `label`, `normalized_rect`) that retain source bounds across repaints and monitor switches, support hover-to-clear when configured, and clear with an empty list. |
| `session_status` | Read the current state (such as `running`, `paused` or `reviewing`), review policy when available, capabilities, Hold state and revision counters. |
| `session_resume` | Read-only check that local control has resumed. It cannot clear a pause, stop, edit or pending review. |
| `session_stop` | Halt automation, release held inputs immediately, and flush pending audio. |

Use `--headless` to hide the HUD or `--hud auto` to tolerate a missing overlay. A headless Owner cannot confirm actions. With no usable display, Linux MCP can still offer tool discovery. See the [runtime matrix](./configuration.md#runtime-matrix).

## DSH official manual recipes

Use one of these two methods for DeepSeek Harness (DSH). Ensure `deskdive` is on the DSH host's `PATH`. Both methods start `deskdive mcp` over stdio. An existing DeskDive daemon retains its review policy. The configuration contract is documented upstream. End-to-end verification of DeskDive with DSH on Windows, macOS and Linux is still pending.

### Option 1. Web or Desktop Connectors

In DSH Web or Desktop, open **Plugins**. If needed, enable **Connectors** under **Experimental**. In **Connectors**, select **+** and **Add MCP server**, then choose a local command (stdio). Use these values in the [Connectors form](https://github.com/deepseek-ai/deepseek-harness/blob/master/packages/experimental/client-ui-connectors/README.md).

| Field | Value |
| --- | --- |
| Server name | `deskdive` |
| Command | `deskdive` |
| Arguments | `mcp` as one argument |

Save the server. If you later use the patch below, remove the duplicate server from the profile first.

### Option 2. Standalone Cordis patch

Save the following [DSH MCP client patch](https://github.com/deepseek-ai/deepseek-harness/blob/master/docs/user/guide/mcp-memory.md#bring-another-mcp-server) as `deskdive.cordis.yml` in a working directory. Leave existing profile files intact.

```yaml
- insert:
    - id: mcp-deskdive
      name: '@deepseek-ai/dsh-mcp-client'
      config:
        serverName: deskdive
        transport: stdio
        command: deskdive
        args: [mcp]
```

Launch DSH from that directory.

```sh
dsh web --patch ./deskdive.cordis.yml
```

For either method, wait for tool discovery and try `mcp__deskdive__session_status` first. It reads session state without requesting an image or sending input. Keep server stdout reserved for JSON-RPC.
