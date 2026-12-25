# Configuration Guide (`deskdive.toml` v1)

DeskDive stores configuration in `~/.config/deskdive/deskdive.toml` (or pass `--config <FILE>` on any command). Secrets never belong in `deskdive.toml`.

Start with the [annotated template](../deskdive.example.toml) or jump to the [action matrix](#action-matrix), [runtime matrix](#runtime-matrix), [recipes A to G](#operational-recipes) or [DSH setup](./cli-and-tui.md#dsh-official-manual-recipes). The [safety guide](../SECURITY.md#what-can-go-wrong-and-how-to-stop) covers the risks and stop controls for each choice.

## Options reference

The **Owner** is the process that controls the desktop. A client attached to a daemon uses that daemon's settings. The review and handoff controls below describe DeskDive v0.5.0. Check the Owner's effective settings before allowing input.

Dotted keys name the TOML table and field. For example, `control.review_policy` means `review_policy` under `[control]`. File edits take effect when you restart the Owner. Reconnecting a client or reloading memory does not reread these settings.

| TOML key | Default | Allowed values | CLI / TUI | Reload / restart | Key effect |
| --- | --- | --- | --- | --- | --- |
| `control.execution_mode` | `"standard"` | `standard`, `step_confirm`, `dry_run`, `guide` | TUI System / local HUD | Live mode control, restart for file edits | Sets whether actions may run. An attached TUI can only tighten the mode. |
| `control.review_policy` | `"standard"` | `standard`, `reduced`, `unattended` | `--review-policy` / local TUI startup | Owner launch | Selects built-in prompts in Standard execution. Unattended needs a local launch choice. |
| `control.unknown_text_focus` | `"block"` | `block`, `confirm` | TOML | Restart | On macOS, permit a local review for a narrow case of unknown focus. Strict entry takes priority. |
| `control.action_block_enabled` | `false` | `true`, `false` | TOML | Restart | Enable Brain `action_block` and legacy MCP `update.block`, up to three steps each. Explicit `desktop_act.workflow` has its own capability check. |
| `routing.prompt_target` | `"local_brain"` | `local_brain`, `agent_shell` | Live picker | Session or restart | Choose a prompt destination independently of the five roles. |
| `shell.selected` | Unset | Configured profile ID | Live picker | Session or restart | Select an installed agent. Required for `agent_shell`. |
| `shell.timeout_secs` | `120` | Integer `1` to `120` | TOML | Restart | Bound the whole agent turn. |
| `ui.voice_transcript` | `false` | Boolean | TOML | Restart | Show one private speech line on the HUD. |
| `ui.native_ocr` | `false` | Boolean | TOML | Restart | Allow macOS Vision to supplement eligible image replies. |
| `screenshots.macos_stream_idle_secs` | `0` | Nonnegative integer | TOML | Restart | Leave at `0` for one-shot capture. A positive value sets the idle timeout in seconds for a reusable [macOS capture stream](./macos.md#display-capture-screencapturekit-and-quartz-fallback). |
| `control.max_hold_ms` | `250` | Integer `1` to `1000` | TOML | Restart | Reject longer holds before pressing. Interruptions release held input early. |
| `control.max_session_micro_usd` | Unset | Nonnegative integer in millionths of a US dollar | TOML | Restart | Limit metered calls. `0` permits only free local routes. |
| `control.monitor_id` | Default desktop area | Display ID string | TOML | Restart | Sets the default display for capture. Clients can override the display per observation request. If the selected display disappears, capture fails until it returns or you change the setting. |
| `control.conversational_pointing` | `false` | `true`, `false` | Hold physical F8 when enabled | Restart | Point out a location during conversation without issuing a click or approval. |
| `policy.allowed_apps` | `[]` | Array of exact app IDs | TOML | Restart | A nonempty list limits app targets to those IDs. |
| `policy.denied_apps` | `[]` | Array of app IDs | TOML | Restart | Block matching app targets even if also allowed. |
| `policy.allowed_url_hosts` | `[]` | Array of hostnames | TOML | Restart | A nonempty list limits explicit `open_url` requests to those hosts. |
| `policy.denied_actions` | `[]` | Array of public action classes | TOML | Restart | Refuse these effects before review. |
| `policy.review_actions` | `[]` | Array of public action classes | TOML | Restart | Require local confirmation for these effects under every review policy. |
| `policy.require_verified_non_protected_entry` | `false` | `true`, `false` | TOML / TUI summary | Restart | Require positive evidence of an unprotected field for text entry. |
| `policy.external` | Unset | Table with `program` and optional `args` string array | TOML | Restart | Run a local evaluator that can require review or deny a step. Failure blocks that step. |
| `privacy.excluded_apps` | `[]` | Array of app IDs | TOML | Restart | Exclude semantic reads and withhold observations if the capture source includes an excluded or unidentified app. |
| `session_events.enabled` | `false` | `true`, `false` | Read via `events --jsonl` | Restart | Keep a bounded, read-only stream of session facts. |
| `frame_tap.enabled` | `false` | `true`, `false` | TOML / status | Restart | Allow a local subscriber to receive clean frames while the indicator and exclusion checks hold. |
| `surface.source` / `surface.external.allow_control` | `"native"` / `false` | `native`, `external` / `true`, `false` | TOML / status | Restart | Bind one surface. External requires `surface.external.program` and starts capture-only. Literal text also requires `surface.external.allow_text`. |
| `logging.level` / `logging.max_file_bytes` | `"warn"` / `2097152` | `off`, `error`, `warn`, `info`, `debug`, `trace` or domain filters / `0` or `4096` to `16777216` | `--log` for level, TOML for size | Process launch | Filter diagnostics and cap each log file. `0` disables file writes. |

The TUI shows a read-only summary of effective review, app scope and strict entry, the config path and a restart hint. When attached to a live daemon, the summary reflects the daemon while the displayed path is the local client configuration path, labeled Client config. Edit policy lists in the Owner's file with your own editor. There is no embedded TOML editor. The separate execution mode picker also accepts live changes. TOML accepts `step-confirm` and `dry-run` as aliases for `step_confirm` and `dry_run`.

### Policy rules in TOML v1

Keep `version = 1`. The new `[policy]` lists `denied_apps`, `denied_actions` and `review_actions` default to empty. An empty list adds no restriction. Use only these 11 public `ActionClass` names in either action list.

`move`, `click`, `drag`, `scroll`, `key`, `text`, `hold`, `focus_window`, `launch_app`, `open_url`, `still_export`.

`read_only` is internal and invalid in a rule. A rule on `text` alone cannot stop keystrokes or a paste shortcut. Match the actual effect, including `key` and `hold` where appropriate. Cleanup and releases always work independently of the lists.

App IDs are trimmed. Empty IDs, control characters and bidirectional formatting controls are invalid. Use the actual application identity. Window titles, substrings, wildcards and regular expressions do not select apps.

- **Windows** resolves `launch_app` to either an executable filename or a registered Start-app `AppUserModelID` (AUMID). `denied_apps` matches an exact executable filename or its `.exe` stem, ignoring ASCII case (`cmd` matches `CMD.EXE` but misses `mycmd.exe`). A filename rule does not necessarily match a registered `AppUserModelID`, so include both the executable name and the registered `AppUserModelID` when restricting a packaged or Start app. `allowed_apps` always requires the exact ID, including the extension when present. See [Windows app identity](./windows.md#app-identity-and-privilege-boundaries).
- **macOS** uses the exact Bundle ID even with an empty exclusion list. A localized display name can change. See [macOS focus checks](./macos.md#focused-text-entry-checks-and-ime).
- **Linux** uses the exact X11 `WM_CLASS` for windows and the exact desktop ID for an app launch. See [Wayland and X11 coverage](./wayland.md#app-exclusion-coverage-at-spi2-and-hold-disclosure).

DeskDive checks the foreground for keys and text, the hit window for pointer input, the corresponding target for a hold, both drag endpoints, the destination of `focus_window` and the resolved app for `launch_app`. Missing identity under an active app rule blocks the effect. If a target changes mid-drag, movement stops and the button is released.

**Upgrade note for `allowed_apps` users.** Explicit `open_url` now ignores both app lists. DeskDive checks the normalized HTTP or HTTPS hostname against `allowed_url_hosts` without resolving a default browser. Host matches are exact and case-insensitive. Include subdomains separately. Browser navigation, redirects and URLs typed into another app are outside this check. To block explicit URL launches, add `denied_actions = ["open_url"]` under `[policy]` or append `"open_url"` to your existing list.

[Guarded workflows](./host-protocol.md#guarded-desktop-workflows) are available by default on capable native hosts even when `action_block_enabled = false`. The Owner checks every step and never grants advance approval to the remaining steps.

## Scope and precedence

### Choosing review at startup

`execution_mode` sets the maximum effect. Restrictions combine in the order `Standard < StepConfirm < DryRun < Guide`. In Standard execution, `review_policy` controls which built-in prompts appear. A stricter mode always wins. For example, a missing credential for a required risk route at host setup forces at least StepConfirm.

- **Standard** is the default. It keeps editing prompts, high-impact prompts and optional risk advice.
- **Reduced** can come from a user-owned default file in the OS account's home directory, a user-owned file chosen with `--config`, or `--review-policy reduced`. If `HOME` or `USERPROFILE` redirects the default path away from the account directory, DeskDive refuses implicit Reduced there. Standard still works. Choose a trusted file explicitly to use a different path.
- **Unattended** requires `--review-policy unattended` on the local Owner or an explicit interactive local TUI startup choice. Setting `review_policy = "unattended"` in TOML alone **fails Owner startup**. It never silently selects another policy. Neither app lists nor strict entry are prerequisites.

Pass `--review-policy <standard|reduced|unattended>` at [Owner startup](./cli-and-tui.md#choosing-review-at-owner-startup) with `run`, `daemon run` or standalone `mcp`. `daemon start` forwards the flag only when explicitly supplied. `mcp --print-config` refuses Unattended. Environment variables, project discovery, attached clients, model requests and companion signals cannot relax review.

### Action matrix

The first three columns use Standard execution. **Direct** means no built-in prompt for that condition. A later rule or optional risk advice can still require review. **Confirm** requires a trusted local physical click. **Plan** sends no input. **Guide** permits observation and annotations without desktop input or launches.

| Condition | Standard | Reduced | Unattended | StepConfirm | DryRun | Guide |
| --- | --- | --- | --- | --- | --- | --- |
| Plain move, click or scroll | Direct | Direct | Direct | Confirm each step | Plan | No input |
| Plain Enter, Return, KP_Enter, Delete or Del | Confirm | Direct | Direct | Confirm | Plan | No input |
| Single Backspace with / without verified editable focus | Direct / Confirm | Direct / Direct | Direct / Direct | Confirm both | Plan | No input |
| Plain multiline text or paste with only `\r` or `\n` as controls | Confirm | Direct | Direct | Confirm | Plan | No input |
| Risky modified combinations, close shortcuts and risky holds | Confirm | Confirm | Direct | Confirm | Plan | No input |
| `shell()` matches, destructive labels (e.g. `删除`, `удалить`), embedded `\x08` or `\x7f`, risky nodes or launches | Confirm | Confirm | Direct | Confirm | Plan | No input |
| Optional `Decider` risk advice | Can add review | Skipped | Skipped | Already requires review | No dispatch | No dispatch |
| `allowed_apps`, `denied_apps`, `allowed_url_hosts` | Enforced | Enforced | Enforced | Enforced before approval | No effect to authorize | No effect to authorize |
| `denied_actions`, `review_actions`, external evaluator | Enforced | Enforced | Enforced | Deny still wins | No dispatch | No dispatch |
| `ProtectedEntry` or missing evidence under strict entry | Block | Block | Block | Block | No entry | No entry |
| `StillExport` with eligible source and directory | Policy applies | Policy applies | Policy applies | Confirm each save | No write | Disabled |
| `PhysicalTakeover` and `Resume` | Pause, retain Standard | Pause, retain Reduced | Pause, local Resume into Standard | Revoke pending approval, keep mode | No input to resume | Free pointer motion during guidance |

A single raw `\x08` becomes Backspace before classification. Clear protection evidence alone does not establish editability. Reduced skips routine editing prompts (`RoutineEdit`) and optional advice. A risky hold or key combination such as Ctrl+Enter, Shift+Delete, Ctrl+Backspace, Ctrl/Cmd+W, Ctrl/Cmd+Q or Alt+F4 still prompts.

The token `del` is evaluated in command and key fields. Its presence in ordinary prose, app IDs or URL paths alone does not trigger a destructive-command warning. After approval, only `open_url` and `launch_app` skip the foreground pixel comparison. They still require stable focus, geometry, evidence and policy checks.

The `HighImpact` checks also cover risky resolved app launches, semantic nodes, Chinese labels such as `付款` and Russian labels such as `опубликовать`. The `shell()` check looks for specific words in text, such as `rm` and `Remove-Item`. It cannot recognize every command. Unattended skips both built-in bands. It cannot waive explicit reviews or create approvals.

Confirmed protected fields block typing, printable keys and paste, including Shift+Insert. A probe timeout cannot clear earlier protection for the same target. Windows and Linux can admit ordinary typing without optional accessibility evidence by default. Strict entry refuses missing evidence with `entry_evidence_required`. On macOS it also overrides the narrow [unknown focus exception](./macos.md#focused-text-entry-checks-and-ime).

Still export requires `[screenshots] dir`, an eligible native session, capture and a visible HUD. The Brain may request one clean frame per turn. `review_actions = ["still_export"]` adds a prompt. No review policy enables an unavailable export.

### Runtime matrix

Check the effective `ReviewStatus` after startup and after a pause. If `review` is missing, treat it as **unknown**. Neither a visible HUD nor a review policy proves confirmation is available. A required review without a trusted local surface returns `confirmation_unavailable` immediately.

| Runtime | Activation | Confirmation available | After an Unattended pause | `ReviewStatus` disclosure |
| --- | --- | --- | --- | --- |
| Native + HUD | Local Owner launch | Physical Confirm on a trusted HUD with live intervention | Physical HUD Resume or Owner's local console | HUD, console and `SupervisionStatus` |
| Native + Headless | Owner with `--headless` on a connected display | No | Owner's local console or restart locally | Startup and supervision status where available |
| Standalone MCP | `deskdive mcp` owns the session | Only via a trusted local HUD | Local Resume only. Restart locally if headless without an interactive console. | `session_status` and `HostCapabilities` |
| Attached MCP | Inherits daemon policy | Only on the Owner's trusted HUD | Owner must resume locally. MCP cannot clear the pause. | Daemon supervision and refreshed `HostCapabilities` |
| ExternalSurface Capture/Control | Owner binds one adapter. Control requires `allow_control`. | Capture cannot act. Control needs a trusted local surface for review. | Local Owner only. Adapter reports cannot resume. | Owner supervision and host capabilities |
| Companion | Owner opts in under `[companion]` | Cannot confirm | Cannot resume | Read-only `SecondaryStatus` |
| No-Display | Linux headless conversation or MCP discovery | No desktop capture, input or Confirm | No desktop control to restore. Start locally with a display for input. | Owner status where available, otherwise unknown |

On physical takeover, DeskDive revokes grants and pending approvals and releases held input. A pause, takeover or loss of the physical input monitor disarms Unattended to Standard and requires local Resume. Tightening execution mode also disarms Unattended for the rest of that session. Relaxing the mode, resetting the session or reconnecting cannot restore it.

Only a verified physical HUD click or the Owner's local interactive console can clear a local-only pause. An attached TUI, `deskdive session resume` over IPC and MCP requests cannot. Resume starts with fresh authority and never replays the interrupted step. [Credential handoff](#d-manual-credential-handoff) also requires local Resume, even under Standard or Reduced.

### Precedence

DeskDive applies these checks in order (`0 -> 8`) to each real effect, including each step in a block. **`Deny > RequireReview > Pass`**. A pass cannot cancel a review, and an approval cannot override a denial.

0. Handle Stop, Pause, revocation, Release, ReleaseAll and held-input cleanup immediately. They bypass review and the evaluator.
1. Check execution mode, authority, origin, cancellation, deadline and physical input monitoring.
2. Validate the target, observation, semantic node, display topology, capabilities and `excluded_apps` coverage.
3. Block `ProtectedEntry` and enforce strict entry evidence.
4. Apply `denied_apps`, `denied_actions`, `allowed_apps` and `allowed_url_hosts`. A local denial ends the check before the evaluator starts.
5. Apply `ReviewPolicy` to the built-in risk bands and optional `Decider` advice.
6. Apply `review_actions` and the external evaluator. Its limits are 250 ms, an 8 KiB request and a 256-byte reply. Failure or an invalid verdict denies the effect.
7. If review is required, obtain physical approval for the displayed proposal and recheck it twice.
8. Recheck immediately before dispatch, send the effect, release held input and verify as applicable. Stale evidence, a changed rule revision or expiry requires fresh admission.

## Operational recipes

Choose one starting point. Merge snippets into the corresponding tables in your config, keeping each header and key only once. Restart the Owner after editing. The `run` examples need a [configured Brain](#why-five-roles-and-why-you-only-need-one-model). If a daemon is already running, check `deskdive daemon status --json` before starting another client.

### A. Attended daily dev

Keep the HUD visible while working in an editor. Start with Standard review and make app launches and explicit URL opens ask every time.

```toml
[control]
execution_mode = "standard"
review_policy = "standard"

[policy]
review_actions = ["launch_app", "open_url"]
```

```sh
deskdive run --text-only --review-policy standard
```

For fewer editing prompts on a later launch, use `--review-policy reduced`. Plain Enter can run a command or submit a form. Plain Delete can remove a file. Both can happen without a prompt under Reduced. Use `step_confirm` if you need to inspect each action.

### B. Trusted local sandbox

Run an autonomous coding agent in a disposable desktop with only the files and accounts it needs. This example blocks explicit launches and still exports and asks for verified text fields.

```toml
[control]
execution_mode = "standard"

[policy]
allowed_apps = []
denied_apps = []
denied_actions = ["launch_app", "open_url", "still_export"]
require_verified_non_protected_entry = true
```

With no resident daemon, use this as the standalone stdio server command in the sandbox.

```sh
deskdive mcp --review-policy unattended
```

Check `session_status` for `review_policy: unattended` and **`app_scope: unrestricted`**. Both app lists are empty, so every reachable app is in scope. Even an allowlist containing only an IDE can expose its integrated terminal. An agent can type commands there, and its own tools operate outside DeskDive. Restrict the sandbox itself. After takeover, [resume locally](#runtime-matrix) into Standard.

### C. Shell and password manager

Block input to sensitive apps and separately exclude them from observations. This Windows example uses executable names for both lists; if you restrict a packaged or Start app launched by `AppUserModelID`, add its registered `AppUserModelID` too. Check which program actually owns the window, especially when a terminal hosts the shell.

```toml
# denied_apps governs actions. Use excluded_apps for screen privacy.
[policy]
denied_apps = ["cmd.exe", "powershell.exe", "pwsh.exe", "WindowsTerminal.exe", "KeePassXC.exe"]

[privacy]
excluded_apps = ["cmd.exe", "powershell.exe", "pwsh.exe", "WindowsTerminal.exe", "KeePassXC.exe"]
```

`denied_apps` alone leaves pixels visible. `excluded_apps` can block the entire observation before cropping, including a crop over a different app. Hide excluded windows before retrying. Substitute [Bundle IDs or X11 classes](#policy-rules-in-toml-v1) on other systems. A password manager's browser extension may share the browser's identity.

### D. Manual credential handoff

Require verified entry evidence, leave Frame Tap off and disable passive Watch. Keep credentials out of prompts and the clipboard.

```toml
[policy]
require_verified_non_protected_entry = true

[frame_tap]
enabled = false

[watch]
enabled = false
```

1. On `protected_entry`, DeskDive refuses automated entry, pauses, revokes control, releases held input and clears pending sensitive data. Check any partial result before continuing. Missing evidence alone can instead return `entry_evidence_required`.
2. **Do not type while `HandoffPending`.** Wait for `HandoffReady` (`handoff_ready: true`). Capture, queued frame delivery, Frame Tap, Watch and recording must be quiet. If they cannot stop, keep the session paused, stop recording and shut down the Owner before typing.
3. Type directly into the app, finish sign-in and move focus away from secrets. Check the screen before a physical HUD Resume or `/resume` in the Owner's own console. Sharing and recording stay off. Handoff takes no automatic screenshot and never replays an interrupted entry.

### E. WSL2, WSLg and read-only containers

Keep a working `DISPLAY` or an explicit [Wayland session](./wayland.md#session-selection). A read-only `/tmp/.X11-unix` can still contain a usable socket. If the display is missing or unreachable and `/tmp/.X11-unix/X0` is a local socket, test it for one command.

```sh
DISPLAY=:0 deskdive doctor --session x11
```

If access is refused, check that you are in the right desktop session and have its X11 authorization. With no usable display, run a text conversation without forcing a display backend.

```sh
deskdive run --headless --text-only
```

On a connected display, `--headless` only hides the HUD and `--text-only` only disables standalone audio. For a separate virtual display test, use the following only on writable Linux with `xvfb-run`, Xvfb and `xauth` installed. The wrapper manages local authorization and cleanup. It does not supply a physical operator or access to the Windows desktop.

```sh
xvfb-run -a deskdive doctor
```

### F. Windows AppContainer and UAC

Check a running daemon from PowerShell in your regular desktop account.

```powershell
deskdive daemon status --json
$LASTEXITCODE
```

- `permission_denied` (exit 5) means the client could not access IPC. An AppContainer can cause this. Run the client and daemon in the same ordinary user session. Keep the pipe permissions intact.
- `input_unavailable` with reason `elevated_target` concerns the target window. Use a non-elevated instance or complete the task manually. A UAC secure desktop may be unobservable. Handle its prompt yourself. See [Windows privilege boundaries](./windows.md#app-identity-and-privilege-boundaries).

### G. Air-gapped local LAN

Use a separate `deskdive.toml` with only local routes. This example assumes a vision-capable Ollama model installed under the tag `local-vision`. Substitute your installed tag and, if needed, the address of a trusted isolated LAN server. Start the Owner with this file. If you attach to a running daemon, its existing routes and budget still apply.

```toml
version = 1

[providers.lan]
kind = "ollama"
endpoint = "http://127.0.0.1:11434"
model = "local-vision"

[routing]
speech = "disabled"
brain = "lan"
decide = "local"
motor = "direct"
verify = "os"

[control]
max_session_micro_usd = 0
```

```sh
deskdive run --config ./deskdive.toml --text-only
```

Any spend limit blocks unpriced cloud calls and stops new billable requests once known spend reaches the limit. At zero, only `FreeLocal` routes remain eligible. DeskDive cannot cap an MCP client's own model calls.

`Local` is a hostname and address heuristic that includes private LAN addresses and `.local` names. It provides no firewall attestation. LAN servers receive screen data. Verify network isolation, proxy settings and the server's own outbound access independently.

## Foreground destination and local aliases

This example sends prompts to an installed Codex CLI. Use `prompt_target = "local_brain"` to keep the normal Brain route. Merge the keys into existing tables.

```toml
[routing]
prompt_target = "agent_shell"

[shell]
selected = "work"
timeout_secs = 120

[shells.work]
kind = "codex"
desktop = "required"

[aliases.apps.editor]
linux = "code"
windows = "Code.exe"
macos = "com.microsoft.VSCode"

[aliases.phrases]
"open my editor" = { launch_app = "editor" }
"switch to editor" = { focus_window = "editor" }
"show docs" = { open_url = "https://example.org/docs" }
"clear my annotations" = { action = "clear" }
```

Profile and app IDs use 1 to 48 ASCII letters, digits, underscores or hyphens. Built-in agents use fixed launch settings. A custom profile uses `kind = "custom"`, an absolute `executable` and an `argv` array. For Agent Client Protocol use `transport = "acp"`. For one-shot text use `transport = "text"` and `desktop = "off"`. Prefer stdin. `input = "argument"` requires one whole `"{prompt}"` element and can expose the prompt in process listings. Keep credentials, environment overrides and shell commands out of profiles.

`desktop = "required"` needs a fresh attachment to the current Owner. `"off"` omits DeskDive desktop access. The agent retains its own local permissions. Replace nonempty legacy `[uplinks]` definitions manually before loading. An empty table is accepted and omitted on save.

Built-in foreground `agent_shell` presets (14 named presets plus `custom`):

| Preset `kind` | Tier | Executable | Transport | Desktop attachment |
| --- | --- | --- | --- | --- |
| `claude` | A | `claude` | `ndjson` | Supported (`claude_config`) |
| `codex` | A | `codex` | `ndjson` | Supported (`codex_override`) |
| `agy` | A | `agy` | `acp` | Supported (`acp`) |
| `opencode` | A | `opencode` | `acp` | Supported (`acp`) |
| `gemini` | A | `gemini` | `acp` | Supported (`acp`) |
| `dsh` | A | `dsh` | `acp` | Supported (`acp`; no `connect dsh` command, manual stdio MCP also works) |
| `cursor` | B | `cursor-agent` | `acp` | Supported (`acp`) |
| `copilot` | B | `copilot` | `acp` | Supported (`acp`) |
| `qwen` | B | `qwen` | `acp` | Supported (`acp`) |
| `goose` | B | `goose` | `acp` | Supported (`acp`) |
| `droid` | B | `droid` | `acp` | Supported (`acp`) |
| `grok` | B | `grok` | `acp` | Supported (`acp`) |
| `cline` | B | `cline` | `acp` | **`desktop = "off"` required** (`McpDelivery::None`) |
| `kiro` | B | `kiro-cli` | `acp` | Supported (`acp`) |
| `custom` | A | *(configured)* | `acp` / `text` | Supported on `acp`; `desktop = "off"` on `text` |

Aliases match the whole phrase after case, spacing and terminal punctuation normalization, up to 80 characters. The allowed `action` values are `clear`, `scroll_up`, `scroll_down`, `page_up` and `page_down`. URLs must be literal HTTP or HTTPS addresses. Patterns, recursion, command templates and reserved controls such as Stop are rejected.

Only CLI, TUI, local text and positively addressed final speech can trigger aliases. An unavailable or denied match ends locally. The expanded operation still needs normal policy and review. Use exact desktop entry IDs on Linux, executable names on Windows and bundle IDs on macOS. Focusing requires one matching window.

## Why five roles (and why you only need one model)

DeskDive separates desktop automation into five independent roles under `[routing]`:

| Role | What it does | Built-in default (no model needed) |
| --- | --- | --- |
| `speech` | Turns voice into text or forwards realtime audio | `"disabled"` (or `"passthrough"` for realtime voice and screen models) |
| `brain` | Reads the goal and screenshot, plans the next step | `"disabled"` until configured for local reasoning |
| `decide` | Fast yes/no/choice guardrails (addressability, risk checks) | `"local"` (built-in deterministic rules) |
| `motor` | Translates a target into pointer coordinates | `"direct"` (direct coordinates, zero CUDA) |
| `verify` | Checks whether an action changed the expected screen/window state | `"os"` (instant OS predicate checks, zero CUDA) |

You can reuse one provider across multiple roles and override `model` per role:

```toml
version = 1

[providers.shared]
kind = "deepseek-chat"
endpoint = "https://api.deepseek.com"
api_key_env = "DEEPSEEK_API_KEY"
credential_name = "work"
thinking = false

[routing]
speech = "disabled"
brain = { provider = "shared", model = "deepseek-chat" }
decide = "local"
motor = "direct"
verify = { provider = "shared", model = "deepseek-reasoner" }

[control]
model_timeout_secs = 60
action_block_enabled = false

[ui]
locale = "en"
hud_scale = 1.0
```

## Explicit model IDs (no hidden stale defaults)

Generic and local provider kinds do **not** silently inject hardcoded legacy model IDs. Set `model = "<your-model-id>"` explicitly (on `[providers.<name>]` or per role inside `[routing]`) for:

- `openai`, `openai-compat`, `openai-compatible`, `openai-responses`
- `anthropic`
- `gemini-http`
- `ollama`
- `openai-transcribe`
- `cerebras`
- `sglang-omni`, `openai-grounding`

If `model` is omitted on these kinds, DeskDive returns a configuration error. Official single-protocol endpoints keep aligned defaults: `deepseek-chat` -> `deepseek-chat`, `gemini-live` -> `gemini-4-live`, and `qwen-omni-realtime` -> `qwen3.8-omni-flash-realtime`.

## Storing API keys privately

Use environment variables (`DEEPSEEK_API_KEY`, `GEMINI_API_KEY`, `DASHSCOPE_API_KEY`, `OPENAI_API_KEY`, `ANTHROPIC_API_KEY`) or DeskDive's owner-only credentials store (`~/.config/deskdive/env`, `chmod 600`):

```sh
# Preferred: reads one secret from stdin (never appears in process argv)
printf '%s\n' "$DEEPSEEK_API_KEY" | deskdive credential set work

# Inspect stored key names (values are never printed)
deskdive credential list
```

Local loopback endpoints (`127.0.0.1`, `localhost`) skip API keys unless you explicitly set `api_key_env` or `credential_name`.

## Pacing, grounding and HUD settings

The [options reference](#options-reference) covers execution mode, review and hold limits. Other `[control]` fields adjust how the desktop reacts.

- `grounding_space` sets the coordinate units for an `openai-grounding` motor. Choose `"pixel"` for zero-based pixels in the image sent to the model, `"normalized"` for values from 0 to 1, or `"norm1000"` for integers from 0 to 1000. Leave it unset to use the adapter's default. DeskDive maps the returned point from the delivered image to the desktop once.
- `pacing` defaults to `"standard"` for human-readable motion. `"fast"` minimizes the pre-click pause. `"calm"` adds a 300 ms guard before clicking. Moving the pointer past the threshold (3 px observed on 2x macOS) cancels the click.
- `interrupt_on_external_input` defaults to `false`. When enabled, external injected input may pause or trigger double-Escape. It cannot approve requests, send F8 cues or restore monitor health.
- `wayland_monitor` defaults to `false`. It enables read-only evdev monitoring for physical interruption tracking on Linux Wayland.
- `wayland_input` defaults to `false`. With `wayland_monitor = true` it enables [native mouse and keyboard input on Hyprland](./wayland.md#hyprland-mouse-and-keyboard-input). On GNOME and COSMIC it is an opt-in gate for RemoteDesktop portal input experiments and stays hardware-gated.
- `wayland_passthrough_layers` defaults to `[]`. It lists layer-shell namespaces, matched exactly, that the Hyprland window check ignores. See [Hyprland window checks](./wayland.md#hyprland-window-checks).
- `wayland_restore_token` defaults to `false`. It permits storing only the ScreenCast selection token privately so repeated Wayland captures can reuse the chosen screen. It grants no input or approval rights.

### Voice capture timing and wake words

Under `[control]`, optional voice settings govern local speech segmentation and wake-word gating:

- `microphone` selects an input by its exact ID from `deskdive doctor --list-microphones`. Use a nonempty string with no leading or trailing whitespace or control characters. Spaces inside the ID are allowed. Omit the field for the system default. An unavailable or ambiguous ID fails explicitly. Run `deskdive doctor --test-microphone` to check the configured input locally.
- `wake_enabled`: `false` by default. When `true`, spoken commands must start with one of `wake_words` before being forwarded to the Brain, and raw audio passthrough to audio-capable Brains is disabled.
- `wake_words`: `[]` by default. Required and must be non-empty when `wake_enabled = true`; entries cannot be blank or contain literal credentials.
- `early_asr_ms`: `250` by default (milliseconds; must be `<= min_silence_ms`). Pause threshold at which a controlled HTTP transcriber (`openai-transcribe`) may send an early preview before the utterance commits.
- `min_silence_ms`: `600` by default (milliseconds; must be `>= early_asr_ms`). Trailing silence required to commit an utterance on a controlled HTTP transcriber. When `[control.speech_eot]` predicts an incomplete turn, the silence window can extend up to `2 * min_silence_ms`.
- `min_speech_ms`: `100` by default (milliseconds; must be `>= 1`). Minimum voiced duration required before starting an utterance, filtering brief isolated noise bursts.

**Wake-word matching rules:**
- Matching checks the start of the transcript after trimming leading whitespace, case-insensitively for ASCII wake words.
- ASCII wake words require a boundary after the word (end of text, whitespace, or an ASCII or fullwidth comma, colon or exclamation mark) so `"Dive"` does not match `"Diver"`. Non-ASCII wake words match as a direct prefix without requiring a space.
- If multiple entries match, the longest wake word wins and the matched prefix plus trailing separators are stripped before execution. Spoken `stop` / `cancel` cues during an active or reviewing turn still work with or without a wake word.

**Local transcription requirement:**
- When `wake_enabled = true`, DeskDive refuses to stream raw microphone PCM to remote speech endpoints (`"Wake words require local transcription"`). Pair `wake_enabled = true` with a loopback HTTP transcriber (`127.0.0.1`, `::1`, or `localhost`, such as `whisper.cpp`, `faster-whisper`, or `LocalAI` using `kind = "openai-transcribe"`).
- If `[control.speech_eot]` is also configured with `wake_enabled = true`, its `endpoint` must likewise resolve to a loopback host (`127.0.0.1`, `::1`, or `localhost`).

### HUD and language

Set the following fields under `[ui]`.

- `locale`: `"en"`, `"zh-cn"`, `"ja"`, `"ko"`, `"es"`, `"pt-br"`, `"ru"`, `"de"`
- `hud_style`: `"pill"`, `"companion"`, `"tray-only"`
- `hud_anchor`: `"top-left"`, `"top-right"`, `"middle-left"`, `"middle-right"`, `"bottom-left"`, `"bottom-right"`
- `hud_scale`: `0.5` to `3.0`
- `hud_monitor`: optional display identifier pinning HUD placement independently of the captured display. Can be overridden per invocation with `--hud-monitor <ID>`.
- `share_annotations`: `false` by default. On Windows, allows only the separate non-interactive passive annotation layer to be shared when display affinity exclusion is effective. Pill, Panel, Canvas, Confirm, review previews, and REC remain excluded.

CLI HUD overrides (per invocation):
- `--hud auto`: falls back gracefully without failing when no overlay surface is available (disclosed in host status).
- `--hud-monitor <ID>`: overrides `[ui] hud_monitor` for the invocation.
- `--locale`, `--hud-style`, `--hud-anchor`, `--hud-scale`, `--hud-top-offset`, `--skin`.

## Privacy, Policy, Surface, Frame Tap, Events, Companion, and Voice Output

These optional tables reject unknown keys. See the [options reference](#options-reference) for defaults and [policy rules](#policy-rules-in-toml-v1) for target matching. Configure only helpers you trust.

```toml
# Uncomment to run an evaluator for each eligible step.
# [policy.external]
# program = "/path/to/evaluator"
# args = []

[surface]
source = "native"

# Set source to "external" and uncomment the adapter to use its frames.
# [surface.external]
# program = "/path/to/surface-adapter"
# args = []
# allow_control = false
# allow_text = false

[frame_tap]
enabled = false
max_fps = 15

[session_events]
enabled = false

[logging]
level = "warn"
format = "text"
max_file_bytes = 2097152
# file = "daemon.log"

[companion]
enabled = false
allow_prompts = false
voice_gate = false
allow_pointer_hint = false

[voice_output]
enabled = false
# endpoint = "https://..."
# model = "..."
# voice = "..."
# sample_rate = 24000
```

- `[policy.external]` accepts a program and arguments for a supervised local evaluator. See the [host protocol](./host-protocol.md) for decisions, refusal codes and the exclusive external surface contract.
- `[frame_tap] max_fps` accepts 1 to 30 and defaults to 15. Sharing stops on unverified exclusion, protected entry, review, pause or stop.
- When events are enabled, run `deskdive events --jsonl --after <sequence>` to read the [Schema 1 event stream](./session-events.md).
- `[logging]` accepts per-domain levels such as `"warn,control=debug"`, `format` as `"text"` or `"jsonl"` and an optional `file`. Use `--log`, `--log-format` or `--log-file` for one invocation. A valid `RUST_LOG` overrides the level filter. Read rotated logs with `deskdive daemon logs`.
- `[companion]` controls companion prompts, voice gating and pointer hints. Physical takeover and F8 always supersede companion hints.
- `[voice_output]` enables optional `/v1/audio/speech` PCM synthesis for committed final replies. It stays silent when the Brain itself emits audio.

## Provider-level options (`[providers.<name>]`)

- `timeout_secs`: optional positive integer (`>= 1`).
- `vision_max_edge`: optional positive pixel limit (`>= 1`); HTTP Brain defaults to `1280` without upscaling.
- `vision_detail`: optional image detail (`auto`, `low`, `high`, or `original`); Gemini Live uses high resolution for omitted, `auto` or `high`, low for `low` and omits `mediaResolution` for `original`.
- `http_headers`: optional map of non-secret public HTTP headers sent on HTTP model and transcription requests only (never on proxy handshakes or WebSocket upgrades).
- `transcription_language`: optional BCP 47 tag sent only on Speech transcription requests, independent of `[ui] locale`.
- `supports_store_false`: opt-in confirmation that a Responses endpoint actually honors `store: false` for client-managed replay (unverified endpoints refuse replay).
- `tools`: explicit toggle for conversational mode (`tools = false` disables tool execution routes).
- `strict_confirmed_playback`: when `true`, fails configuration unless the provider supports confirmed playback timing (`PlaybackPrecision::Confirmed`).
- `[providers.<name>.lifecycle]`: optional capability declarations (`install_snapshot`, `drain`, `frame_delivery`, `pointing`, all `false` by default) for realtime/lifecycle endpoints. See [`realtime.md`](./realtime.md).
- `[providers.<name>.cache]`: optional prompt caching fields (`prompt_cache_key`, `anthropic_breakpoint`, `gemini_prefix`, `cache_prompt`, `id_slot`, `keep_alive`).

Ollama Cloud credentials: only HTTPS requests targeting `ollama.com` resolve the default Ollama Cloud API key; HTTP, localhost, custom endpoints, and lookalike hostnames never receive a default cloud key unless `api_key_env` or `credential_name` is set explicitly.

## Optional local recording, screenshots, watch, and EOT

- `[recording]` (human-initiated only via CLI/TUI/popover; never exposed to AI models or MCP): `output_dir`, `include_hud` (`true` by default), `max_disk_mb` (optional cap; old recordings are never auto-deleted).
- `[screenshots]` (Still Export, off by default): set `dir` to enable one clean frame export per turn via `save_screenshot` in `"standard"` or `"step_confirm"`. Paths and image bytes never enter model feedback or memory.
- `[watch]`: optional passive monitor (`enabled = false`, `interval_ms = 2000`, `allow_remote = false`, optional `max_calls`, `condition`).
- `[control.speech_eot]`: optional external HTTP end-of-turn sidecar (`enabled = false`, optional `endpoint`, `timeout_ms`, `threshold`).

## Network proxies

Model HTTP requests and WebSocket upgrades honor `HTTP_PROXY`, `HTTPS_PROXY`, `ALL_PROXY` (and lowercase variants) plus `NO_PROXY`, supporting `http://` CONNECT tunnels and `socks5://` / `socks5h://` proxies. When no explicit proxy rule applies, system proxy settings are consulted on macOS and Windows. A failed WebSocket tunnel is never retried directly. Unsupported proxy schemes fail cleanly without leaking credentials. Provider-configured `http_headers` are never attached to proxy handshakes or WebSocket upgrade requests. Default `doctor` and `provider test` probes connect directly without authentication headers. Use `doctor --auth` to check active routes through the configured transport with their credentials.

## Upgrading from v0.3

Existing `v0.3` configs (`[profiles.*]` + string `[routing]`) continue to load automatically in `v0.5.0`. To convert to `version = 1`:

```sh
# Preview the exact unified diff without modifying anything
deskdive config migrate --preview

# Apply the migration after saving a private backup
deskdive config migrate --apply
```

Run `deskdive config show --json` afterwards to verify the resolved providers and role bindings.
