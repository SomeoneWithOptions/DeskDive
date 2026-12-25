<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../../assets/deskdive-logo-dark.png">
  <source media="(prefers-color-scheme: light)" srcset="../../assets/deskdive-logo-light.png">
  <img alt="DeskDive" src="../../assets/deskdive-logo-light.png" width="300">
</picture>

# DeskDive

**Gib jedem KI-Modell oder Coding-Agent native Desktop-Augen und Hände auf Linux, macOS und Windows.**
**Ein einzelnes Rust-Binary (`<= 21 MiB`). Jedes Modell. Physische Eingabe pausiert sofort, Confirm bleibt außerhalb von MCP.**

<sub>Upgrade von v0.4? Siehe <a href="https://deskdive.dev/notes/v0-5-architecture/de/">v0.5.0 Architektur- und Upgrade-Hinweis</a>.</sub>

<p>
  <a href="../../README.md">English</a> |
  <a href="../../README.zh-CN.md">简体中文</a> |
  <strong>Deutsch</strong> |
  <a href="../../docs/i18n/README.ja.md">日本語</a> |
  <a href="../../docs/i18n/README.ko.md">한국어</a> |
  <a href="../../docs/i18n/README.es.md">Español</a> |
  <a href="../../docs/i18n/README.pt-BR.md">Português</a> |
  <a href="../../docs/i18n/README.ru.md">Русский</a>
</p>

<p>
  <a href="https://github.com/lymvista/DeskDive/stargazers"><img alt="GitHub Stars" src="https://img.shields.io/github/stars/lymvista/DeskDive?style=flat-square&amp;color=D94E28"></a>
  <a href="https://github.com/lymvista/DeskDive/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/lymvista/DeskDive/actions/workflows/ci.yml/badge.svg"></a>
  <a href="../../Cargo.toml"><img alt="Rust" src="https://img.shields.io/badge/Rust-111214?style=flat-square&amp;logo=rust&amp;logoColor=white"></a>
  <a href="../../LICENSE-MIT"><img alt="MIT / Apache-2.0" src="https://img.shields.io/badge/MIT%20%2F%20Apache--2.0-111214?style=flat-square"></a>
  <a href="https://deskdive.dev/"><img alt="Linux · macOS · Windows" src="https://img.shields.io/badge/Linux%20%C2%B7%20macOS%20%C2%B7%20Windows-262B36?style=flat-square"></a>
  <a href="https://deskdive.dev/de/"><img alt="deskdive.dev" src="https://img.shields.io/badge/deskdive.dev-D94E28?style=flat-square"></a>
</p>
<p>
  <a href="https://deskdive.dev/mcp-coding-agents/"><img alt="MCP" src="https://img.shields.io/badge/MCP-D94E28?style=flat-square"></a>
  <a href="../../skills/deskdive/SKILL.md"><img alt="Claude Code" src="https://img.shields.io/badge/Claude%20Code-1F242D?style=flat-square&amp;logo=anthropic&amp;logoColor=white"></a>
  <a href="../../skills/deskdive/SKILL.md"><img alt="Codex" src="https://img.shields.io/badge/Codex-1F242D?style=flat-square"></a>
  <a href="../../skills/deskdive/SKILL.md"><img alt="Cursor" src="https://img.shields.io/badge/Cursor-1F242D?style=flat-square"></a>
  <a href="../../skills/deskdive/SKILL.md"><img alt="OpenCode" src="https://img.shields.io/badge/OpenCode-1F242D?style=flat-square"></a>
  <a href="../../skills/deskdive/SKILL.md"><img alt="Copilot" src="https://img.shields.io/badge/Copilot-1F242D?style=flat-square&amp;logo=githubcopilot&amp;logoColor=white"></a>
  <a href="../../skills/deskdive/SKILL.md"><img alt="Antigravity" src="https://img.shields.io/badge/Antigravity-1F242D?style=flat-square"></a>
  <a href="../../docs/configuration.md"><img alt="Ollama" src="https://img.shields.io/badge/Ollama-1F242D?style=flat-square&amp;logo=ollama&amp;logoColor=white"></a>
  <a href="../../docs/configuration.md"><img alt="DeepSeek" src="https://img.shields.io/badge/DeepSeek-1F242D?style=flat-square"></a>
  <a href="../../docs/configuration.md"><img alt="Gemini" src="https://img.shields.io/badge/Gemini-1F242D?style=flat-square&amp;logo=googlegemini&amp;logoColor=white"></a>
</p>

<p><sub><strong>Offizielle Website &amp; Downloads:</strong> <a href="https://deskdive.dev/">deskdive.dev</a> und <a href="https://github.com/lymvista/DeskDive/releases">GitHub Releases</a>.</sub></p>

<img alt="DeskDive steuert Google Chrome und Excalidraw mit HUD-Ausschluss, lokalem Confirm-Gate und Sofortstopp" src="../../assets/deskdive-demo.gif" width="880">

<sub>X11-Lauf: HUD bleibt außerhalb der Screenshots, Reset stoppt bei lokalem <code>Confirm action?</code>, Stop in <code>10.74 ms</code>, Cancel in <code>15.89 ms</code>.</sub>

</div>

- **Menschliche Eingaben haben Vorrang.** Physische Maus- oder Tastatureingaben pausieren Läufe und lösen gehaltene Tasten. `Confirm`-Karten erfordern einen lokalen Klick und sind für MCP unerreichbar.
- **Nativer OS-Daemon ohne Browser-Runtime.** Direkte Nutzung von `MIT-SHM`, `ScreenShot2`, `ScreenCaptureKit` und `Win32` mit Click-Through-HUD und ohne CUDA-Pflicht.
- **Im bestehenden Agent oder eigenständig.** Per stdio-MCP an 6 Coding-Agents anbinden, lokale Foreground-CLIs starten oder offline mit `Ollama` betreiben.

---

## Schnellstart

### Mit deinem Coding-Agent einrichten (empfohlen)

Füge diesen Prompt in Claude Code, Codex, OpenCode, Cursor, Antigravity oder GitHub Copilot CLI ein (oder `npx skills add lymvista/DeskDive`):

```text
Read https://raw.githubusercontent.com/lymvista/DeskDive/main/skills/deskdive/SKILL.md and set up DeskDive for me. Install the binary, run `deskdive self-check` and `deskdive doctor --json`, and register it with `deskdive connect <claude-code|codex|opencode|cursor|antigravity|github-copilot>` without changing existing providers or environment variables.
```

### Direkt installieren und prüfen (ohne API-Key)

```sh
# Linux oder macOS (Linux-Release-Archive enthalten Wayland-Support)
curl -fsSL https://deskdive.dev/install.sh | sh
# Aus dem Quellcode (v0.5.1, Rust 1.89+; unter Linux --features wayland)
cargo install --locked --git https://github.com/lymvista/DeskDive
```

```powershell
# Windows (PowerShell)
irm https://deskdive.dev/install.ps1 | iex
```

Vor dem Hinterlegen von API-Keys prüfen (`self-check` läuft strikt offline; `doctor` fragt konfigurierte Endpunkte ab):

```sh
deskdive self-check
deskdive doctor --json
```

<details>
<summary>Direkte v0.5.1-Archive, SHA256SUMS-Prüfung und Hinweise für den ersten Start</summary>

| Plattform | Archiv (`SHA256SUMS` daneben) | Target-Triple |
| --- | --- | --- |
| Windows x64 | [`deskdive-x86_64-pc-windows-msvc.zip`](https://github.com/lymvista/DeskDive/releases/download/v0.5.1/deskdive-x86_64-pc-windows-msvc.zip) | `x86_64-pc-windows-msvc` |
| macOS Apple Silicon | [`deskdive-aarch64-apple-darwin.tar.gz`](https://github.com/lymvista/DeskDive/releases/download/v0.5.1/deskdive-aarch64-apple-darwin.tar.gz) | `aarch64-apple-darwin` |
| macOS Intel | [`deskdive-x86_64-apple-darwin.tar.gz`](https://github.com/lymvista/DeskDive/releases/download/v0.5.1/deskdive-x86_64-apple-darwin.tar.gz) | `x86_64-apple-darwin` |
| Linux x86_64 | [`deskdive-x86_64-unknown-linux-gnu.tar.gz`](https://github.com/lymvista/DeskDive/releases/download/v0.5.1/deskdive-x86_64-unknown-linux-gnu.tar.gz) | `x86_64-unknown-linux-gnu` |
| Linux ARM64 | [`deskdive-aarch64-unknown-linux-gnu.tar.gz`](https://github.com/lymvista/DeskDive/releases/download/v0.5.1/deskdive-aarch64-unknown-linux-gnu.tar.gz) | `aarch64-unknown-linux-gnu` |

- **Windows**: Release-Builds stammen aus GitHub Actions, während die Produktionssignierung eingerichtet wird. Prüfsummen vergleichen mit [`SHA256SUMS`](https://github.com/lymvista/DeskDive/releases/download/v0.5.1/SHA256SUMS)
- **macOS**: Noch nicht signiert oder notarisiert. Nach der Prüfsummenkontrolle `xattr -d com.apple.quarantine "$(command -v deskdive)"` ausführen und Bildschirmaufnahme sowie Bedienungshilfen freigeben. [docs/macos.md](../../docs/macos.md)
- **Linux X11 / Wayland**: Enthält `--features wayland`, Basis `GLIBC 2.39` (Ubuntu 24.04). KDE Plasma benötigt einmalig `deskdive register`. [docs/wayland.md](../../docs/wayland.md)
- Offizielle Downloads gibt es nur auf GitHub Releases und `deskdive.dev`. Signaturstatus: [SECURITY.md](../../SECURITY.md#current-signing-and-audit-status)

</details>

### Vier Nutzungswege

![Zwei Wege zur Verbindung von Coding-Agents mit DeskDive: eingehendes stdio-MCP und ausgehende Foreground-CLIs](../../assets/deskdive-agent-flow.png)

1. **Desktop-Tools per MCP für deinen Coding-Agent**: `deskdive connect claude-code` (auch `codex`, `opencode`, `cursor`, `antigravity`, `github-copilot`; 6 stdio-Tools, `workflow_v1` mit bis zu 12 Schritten).
2. **Installierten Foreground-Agent starten**: `agent_shell` bietet 14 benannte CLIs plus `custom` (eigene Auth bleibt erhalten; `dsh` hat kein `connect dsh`; `cline` benötigt `desktop = "off"`).
3. **Lokal mit Ollama arbeiten**: `brain` auf `http://127.0.0.1:11434` legen, mit `max_session_micro_usd = 0` kostenpflichtige Cloud-Aufrufe sperren und lokale Defaults nutzen ([Local-First](https://deskdive.dev/local-first/) · [Kostenlimits](https://deskdive.dev/skydive-cost-math/)).
4. **Live-Sprache, Annotationen oder Guide-Modus**: Ziele nur markieren, ohne einen Klick auszulösen (Guide injiziert keine Eingaben).

| Modus / Policy | Verhalten | Grenze |
| --- | --- | --- |
| `Standard` | Fragt bei riskanten Schritten über lokales HUD `Confirm` | Standardwert; MCP kann nicht bestätigen |
| `Reduced` | Überspringt Rückfragen für normale Bearbeitungen | Regeln, Sperren und geschützte Eingaben bleiben aktiv |
| `Unattended` | Überspringt auch eingebaute Hochrisiko-Dialoge | Nur lokaler Start; Pause setzt auf `Standard` zurück |
| `Guide` | Nur Beobachtung und Markierungen | Keine Eingabeinjektion bis zum Moduswechsel |
| `Watch` | Passive Bedingungsprüfung (standardmäßig aus) | Normale Pause stoppt `Watch`/Aufnahme nicht zwingend |

---

## Über 4 Desktop-Umgebungen verifiziert

Die gestrippten `acc5e6b`-Referenzbuilds liegen bei **`14.3-18.1 MiB`** unter dem Limit von `21 MiB` (`392` `Cargo.lock`-Pakete; Windows-Release nutzt `msvc`, `15.191 MiB` ist GNU-Ref).

| Umgebung | Ref-Größe | Messwerte | Umfang |
| --- | --- | --- | --- |
| **Linux X11** | `17.182 MiB` | `5.74 ms` 1080p-Capture, `10.74 ms` Stop-Ack, `2,791/0/12` auf `X11 :98` (`066d12e`) | Capture, Eingabe, HUD, lokales Confirm |
| **Linux Wayland** | `18.057 MiB` | KWin `ScreenShot2` `21.24 ms`, Sway `1.0 <-> 1.5` | Nur Capture; native Eingabe & `evdev` offen |
| **macOS ARM64** | `14.342 MiB` | `5.57-10.63 ms p50` Übernahme, `60.7 ms` Vision-OCR (M4) | ScreenCaptureKit-Skalierung; USB-HID offen |
| **Windows x64** | `15.191 MiB` (GNU-Ref) | `2.57 ms` QMP-Esc, `69.09 ms` UIA FocusedEntry | WGC vs GDI `unmeasured`; Release nutzt `msvc` |

Alle 6 Builds, Deltas und Hardware-Grenzen: [docs/benchmarks.md](../../docs/benchmarks.md) · [inside-deskdive](https://deskdive.dev/inside-deskdive/).

---

## Architektur

![Vier-Schichten-Architektur von DeskDive](../../assets/deskdive-how-it-works.png)

Vier Schichten trennen Sicherheit vom Modell: Einstieg (`ui`, `mcp`, `agent_shell`, CLI, HUD), Single-Writer-Daemon (`0600` Unix-Socket in `0700`-Ordner oder SID-Named-Pipe) mit `PolicyGate` und lokalem `Confirm`, 5-Rollen-Router mit `workflow_v1` sowie vier native Backends plus optionales `ExternalSurface` und `Frame Tap`. Siehe [docs/architecture.md](../../docs/architecture.md).

---

## Sicherheit und Datenabfluss

| Befehl / Modus | Verlässt den Rechner | Ziel |
| --- | --- | --- |
| `deskdive self-check` | Nichts (strikt lokale Offline-Prüfung) | Lokal |
| `doctor` / `doctor --auth` | Probes / authentifizierte HTTP-Katalog- & WS-Prüfung (ohne Medien) | Konfigurierte Ziele |
| Lokales `Ollama` (`127.0.0.1`) | Nichts verlässt das Gerät (LAN-Hosts verlassen das Gerät) | Loopback `127.0.0.1` |
| Cloud HTTP / Realtime APIs | HUD-bereinigte Frames, Prompts, optionales Mikrofon-Audio | Konfigurierte URL |

Keine eingebaute Telemetrie oder Absturzübertragung. Details zu `zeroize` und Logging: [SECURITY.md](../../SECURITY.md) · [what-leaves-your-computer](https://deskdive.dev/what-leaves-your-computer/).

---

## DeskDive vs OpenAI Skydive

![Gemessene DeskDive-Builds und Plattformzeiten](../../assets/deskdive-benchmarks.png)

| Dimension | DeskDive | OpenAI Skydive |
| --- | --- | --- |
| Lizenz | `MIT OR Apache-2.0` | Proprietär |
| Modelle | Beliebige lokale oder Cloud-Modelle in 5 Rollen | Nur OpenAI-Modelle |
| Plattformen | Linux (X11 & Wayland), macOS, Windows | macOS & Windows ChatGPT-App (kein Linux) |
| Schnittstellen | TUI (8 Sprachen), 18/19 CLI (`--json`), MCP, `agent_shell` | Consumer-Desktop-UI |
| Verteilung | Einzelbinary (`<= 21 MiB`), eigene Keys oder lokal | Abo-Tarif (siehe datierte Seiten) |

Datierte Preise und regionale Hinweise: [Vergleich](https://deskdive.dev/openai-skydive-alternative/) · [Kosten](https://deskdive.dev/skydive-cost-math/) · [EEA/UK/CH](https://deskdive.dev/openai-skydive-alternative-eu-uk/).

---

## FAQ

- **Brauche ich eine GPU oder einen API-Key?** Nein. `self-check`, `doctor` und Standard-`motor`/`verify` laufen ohne CUDA; `Ollama` funktioniert lokal.
- **Ersetzt DeskDive meinen Coding-Agent?** Nein. Hosts starten `deskdive mcp` ohne Einstellungsänderung, oder DeskDive startet installierte CLIs (`dsh` ohne `connect dsh`; `cline` mit `desktop = "off"`).
- **Was läuft auf Wayland, macOS und Windows?** X11 vollständig; Wayland aktuell nur Capture; macOS und Windows nativ mit dokumentierten Lücken in [docs/benchmarks.md](../../docs/benchmarks.md).
- **Welche Daten verlassen meinen Rechner?** Nur `127.0.0.1`, `::1` und `localhost` bleiben lokal; LAN und Cloud empfangen konfigurierte Daten. Siehe [what-leaves-your-computer](https://deskdive.dev/what-leaves-your-computer/).
- **Kann MCP Confirm bestätigen?** Nein. `Confirm` braucht einen lokalen HUD-Klick. `Unattended` gilt nur ab lokalem Start und lässt Sperren sowie geschützte Felder aktiv.
- **Wie prüfe ich offizielle Downloads?** Nur über GitHub Releases oder `deskdive.dev` laden und `SHA256SUMS` prüfen: [SECURITY.md](../../SECURITY.md#current-signing-and-audit-status).

---

## Dokumentation und Community

- **Handbücher**: [Architecture](../../docs/architecture.md) · [Configuration](../../docs/configuration.md) · [CLI &amp; TUI](../../docs/cli-and-tui.md) · [Host Protocol](../../docs/host-protocol.md) · [Realtime](../../docs/realtime.md) · [Session Events](../../docs/session-events.md) · [Benchmarks](../../docs/benchmarks.md) · [macOS](../../docs/macos.md) · [Windows](../../docs/windows.md) · [Wayland &amp; X11](../../docs/wayland.md)
- **Web & KI**: [deskdive.dev](https://deskdive.dev/de/) · [v0.5.0 Note](https://deskdive.dev/notes/v0-5-architecture/de/) · [Privacy](https://deskdive.dev/what-leaves-your-computer/) · [`latest.json`](https://deskdive.dev/latest.json) · [`llms.txt`](https://deskdive.dev/llms.txt) · [`SKILL.md`](../../skills/deskdive/SKILL.md)
- **Community**: [Discussions](https://github.com/lymvista/DeskDive/discussions) · [CONTRIBUTING.md](../../CONTRIBUTING.md) · [GOVERNANCE.md](../../GOVERNANCE.md) · [CODE_OF_CONDUCT.md](../../CODE_OF_CONDUCT.md) · [ACCESSIBILITY.md](../../ACCESSIBILITY.md) · [SECURITY.md](../../SECURITY.md#current-signing-and-audit-status) · [NOTICE](../../NOTICE) · [`MIT`](../../LICENSE-MIT) OR [`Apache-2.0`](../../LICENSE-APACHE)
