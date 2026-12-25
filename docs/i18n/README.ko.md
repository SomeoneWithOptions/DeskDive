<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../../assets/deskdive-logo-dark.png">
  <source media="(prefers-color-scheme: light)" srcset="../../assets/deskdive-logo-light.png">
  <img alt="DeskDive" src="../../assets/deskdive-logo-light.png" width="300">
</picture>

# DeskDive

**Linux, macOS, Windows에서 어떤 AI 모델이나 코딩 Agent에도 네이티브 데스크톱 제어 능력을 제공합니다.**
**단일 경량 Rust 바이너리(`<= 21 MiB`). 모델 자유. 물리 입력 시 일시 정지, 로컬 Confirm은 MCP 외부에 격리됩니다.**

<sub>v0.4에서 업그레이드하시나요? <a href="https://deskdive.dev/notes/v0-5-architecture/ko/">v0.5.0 아키텍처 및 업그레이드 안내</a>를 참고하세요.</sub>

<p>
  <a href="../../README.md">English</a> |
  <a href="../../README.zh-CN.md">简体中文</a> |
  <a href="../../docs/i18n/README.de.md">Deutsch</a> |
  <a href="../../docs/i18n/README.ja.md">日本語</a> |
  <strong>한국어</strong> |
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
  <a href="https://deskdive.dev/ko/"><img alt="deskdive.dev" src="https://img.shields.io/badge/deskdive.dev-D94E28?style=flat-square"></a>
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

<p><sub><strong>공식 웹사이트 및 다운로드:</strong> <a href="https://deskdive.dev/">deskdive.dev</a> 및 <a href="https://github.com/lymvista/DeskDive/releases">GitHub Releases</a>.</sub></p>

<img alt="Google Chrome과 Excalidraw를 제어하는 DeskDive: HUD 제외, 로컬 Confirm, 즉시 중지" src="../../assets/deskdive-demo.gif" width="880">

<sub>X11 실행 데모: HUD는 프레임에서 제외되고 캔버스 초기화는 로컬 <code>Confirm action?</code>에서 대기합니다. Stop <code>10.74 ms</code>, Cancel <code>15.89 ms</code>.</sub>

</div>

- **사용자 입력이 자동 실행보다 우선합니다.** 마우스나 키보드를 움직이면 즉시 일시 정지하고 눌린 키를 해제합니다. `Confirm` 카드는 로컬 클릭만 허용되며 MCP로 승인할 수 없습니다.
- **브라우저 런타임 없는 네이티브 데몬.** `MIT-SHM`, `ScreenShot2`, `ScreenCaptureKit`, `Win32`를 직접 호출하며 기본 설정에 CUDA가 필요 없습니다.
- **기존 Agent 연동 및 단독 실행 모두 지원.** stdio MCP로 6개 호스트에 연결하거나 설치된 포그라운드 CLI를 실행하고, `Ollama`로 오프라인 실행할 수 있습니다.

---

## 빠른 시작

### 코딩 Agent로 설정(권장)

아래 프롬프트를 Claude Code, Codex, OpenCode, Cursor, Antigravity 또는 GitHub Copilot CLI에 붙여 넣으세요(`npx skills add lymvista/DeskDive` 가능):

```text
Read https://raw.githubusercontent.com/lymvista/DeskDive/main/skills/deskdive/SKILL.md and set up DeskDive for me. Install the binary, run `deskdive self-check` and `deskdive doctor --json`, and register it with `deskdive connect <claude-code|codex|opencode|cursor|antigravity|github-copilot>` without changing existing providers or environment variables.
```

### 직접 설치 및 확인(API 키 불필요)

```sh
# Linux 또는 macOS(Linux 배포본은 Wayland 지원 포함)
curl -fsSL https://deskdive.dev/install.sh | sh
# 소스 빌드(v0.5.1, Rust 1.89+, Linux는 --features wayland 추가)
cargo install --locked --git https://github.com/lymvista/DeskDive
```

```powershell
# Windows(PowerShell)
irm https://deskdive.dev/install.ps1 | iex
```

API 키 추가 전에 환경을 확인하세요(`self-check`는 완전 오프라인, `doctor`는 설정된 엔드포인트 프로브 수행):

```sh
deskdive self-check
deskdive doctor --json
```

<details>
<summary>v0.5.1 직접 다운로드, SHA256SUMS 검증 및 OS 첫 실행 안내</summary>

| 플랫폼 | 아카이브(`SHA256SUMS` 포함) | 타깃 트리플 |
| --- | --- | --- |
| Windows x64 | [`deskdive-x86_64-pc-windows-msvc.zip`](https://github.com/lymvista/DeskDive/releases/download/v0.5.1/deskdive-x86_64-pc-windows-msvc.zip) | `x86_64-pc-windows-msvc` |
| macOS Apple Silicon | [`deskdive-aarch64-apple-darwin.tar.gz`](https://github.com/lymvista/DeskDive/releases/download/v0.5.1/deskdive-aarch64-apple-darwin.tar.gz) | `aarch64-apple-darwin` |
| macOS Intel | [`deskdive-x86_64-apple-darwin.tar.gz`](https://github.com/lymvista/DeskDive/releases/download/v0.5.1/deskdive-x86_64-apple-darwin.tar.gz) | `x86_64-apple-darwin` |
| Linux x86_64 | [`deskdive-x86_64-unknown-linux-gnu.tar.gz`](https://github.com/lymvista/DeskDive/releases/download/v0.5.1/deskdive-x86_64-unknown-linux-gnu.tar.gz) | `x86_64-unknown-linux-gnu` |
| Linux ARM64 | [`deskdive-aarch64-unknown-linux-gnu.tar.gz`](https://github.com/lymvista/DeskDive/releases/download/v0.5.1/deskdive-aarch64-unknown-linux-gnu.tar.gz) | `aarch64-unknown-linux-gnu` |

- **Windows**: 정식 서명 준비 기간에는 GitHub Actions 빌드를 체크섬과 함께 제공합니다. 확인 대상: [`SHA256SUMS`](https://github.com/lymvista/DeskDive/releases/download/v0.5.1/SHA256SUMS)
- **macOS**: 아직 서명·공증되지 않았습니다. 체크섬 확인 후 `xattr -d com.apple.quarantine "$(command -v deskdive)"`를 실행하고 화면 기록·손쉬운 사용 권한을 부여하세요. [docs/macos.md](../../docs/macos.md)
- **Linux X11 / Wayland**: `--features wayland` 포함, `GLIBC 2.39`(Ubuntu 24.04) 기준. KDE Plasma는 최초 1회 `deskdive register`가 필요합니다. [docs/wayland.md](../../docs/wayland.md)
- 공식 다운로드는 GitHub Releases와 `deskdive.dev`뿐입니다. 서명 상태: [SECURITY.md](../../SECURITY.md#current-signing-and-audit-status)

</details>

### 4가지 사용 방법

![코딩 Agent와 DeskDive를 연결하는 두 가지 방향: 인바운드 stdio MCP와 아웃바운드 포그라운드 CLI](../../assets/deskdive-agent-flow.png)

1. **코딩 Agent에 MCP 데스크톱 도구 연결**: `deskdive connect claude-code`(`codex`, `opencode`, `cursor`, `antigravity`, `github-copilot` 지원; 도구 6개, 최대 12단계 `workflow_v1`).
2. **설치된 포그라운드 Agent 실행**: `agent_shell`에서 14개 프리셋과 `custom` 제공(기존 인증 유지, `dsh`는 `connect dsh` 없음, `cline`은 `desktop = "off"` 필수).
3. **로컬 Ollama 오프라인 실행**: `brain`을 `http://127.0.0.1:11434`로 지정하고 `max_session_micro_usd = 0`으로 과금 클라우드 호출을 차단하며 기본 로컬 `motor`/`verify` 유지([로컬 설정](https://deskdive.dev/local-first/) · [비용 한도](https://deskdive.dev/skydive-cost-math/)).
4. **실시간 음성, 주석, Guide 모드**: 화면을 강조 표시만 하고 클릭하지 않습니다(모드 변경 전 입력 없음).

| 모드 / 정책 | 동작 | 경계 |
| --- | --- | --- |
| `Standard` | 위험 작업 시 로컬 HUD `Confirm` 요청 | 기본값; MCP 승인 불가 |
| `Reduced` | 일반 편집 확인 생략 | 명시 규칙·거부 목록·보호 입력 유지 |
| `Unattended` | 내장 고영향 확인도 생략 | 로컬 시작 전용; 일시 정지 시 `Standard` 복귀 |
| `Guide` | 관찰 및 화면 표시 전용 | 모드 전환 전 입력 주입 없음 |
| `Watch` | 수동 조건 감시(기본 꺼짐) | 일반 일시 정지 후에도 계속 실행될 수 있음 |

---

## 4개 데스크톱 환경 검증 요약

`acc5e6b` 참조 빌드는 **`14.3-18.1 MiB`**(상한 `21 MiB`, `Cargo.lock` `392`개 패키지; 공식 Windows 배포본은 `msvc`, 아래 `15.191 MiB`는 GNU 참조치).

| 환경 | 참고 크기 | 측정 요약 | 지원 범위 |
| --- | --- | --- | --- |
| **Linux X11** | `17.182 MiB` | `5.74 ms` 1080p 캡처, `10.74 ms` Stop, `2,791/0/12`(`X11 :98`, `066d12e`) | 캡처·입력·HUD·로컬 Confirm 전체 지원 |
| **Linux Wayland** | `18.057 MiB` | KWin `ScreenShot2` `21.24 ms`, Sway `1.0 <-> 1.5` | 캡처 전용; 입력 및 `evdev` 실기기 대기 |
| **macOS ARM64** | `14.342 MiB` | `5.57-10.63 ms p50` 해제, M4 Vision OCR `60.7 ms` | ScreenCaptureKit 축소; USB HID 미측정 |
| **Windows x64** | `15.191 MiB`(GNU 참조) | `2.57 ms` QMP Esc, `69.09 ms` UIA FocusedEntry | WGC/GDI 비교 `unmeasured`; 배포본은 `msvc` |

전체 6개 빌드와 미측정 한계: [docs/benchmarks.md](../../docs/benchmarks.md) · [inside-deskdive](https://deskdive.dev/inside-deskdive/).

---

## 아키텍처

![DeskDive 4계층 아키텍처](../../assets/deskdive-how-it-works.png)

모델 외부에 안전 장치를 두는 4계층 구조입니다. 진입 계층(`ui`, `mcp`, `agent_shell`, CLI, HUD), 단일 작성자 데몬(`0700` 디렉터리 내 `0600` Unix 소켓 또는 SID 제한 Named Pipe) + `PolicyGate`, 5역할 라우터와 `workflow_v1`, 4개 네이티브 백엔드 및 선택형 `ExternalSurface`/`Frame Tap`. [docs/architecture.md](../../docs/architecture.md) 참고.

---

## 보안 및 데이터 경계

| 명령 / 모드 | 외부로 나가는 데이터 | 대상 |
| --- | --- | --- |
| `deskdive self-check` | 없음(완전 오프라인 로컬 점검) | 로컬 |
| `doctor` / `doctor --auth` | 프로브 / 인증된 HTTP 카탈로그 및 WS 핸드셰이크(미디어 없음) | 설정된 엔드포인트 |
| 로컬 `Ollama`(`127.0.0.1`) | 기기 외부 전송 없음(LAN은 외부 전송) | 루프백 |
| 클라우드 HTTP / Realtime API | HUD 제외 프레임, 프롬프트, 선택적 마이크 오디오 | 설정된 URL |

내장 분석·크래시 전송은 없습니다. 상세: [SECURITY.md](../../SECURITY.md) · [what-leaves-your-computer](https://deskdive.dev/what-leaves-your-computer/).

---

## DeskDive vs OpenAI Skydive

![DeskDive 측정 빌드 및 플랫폼 지연 시간](../../assets/deskdive-benchmarks.png)

| 항목 | DeskDive | OpenAI Skydive |
| --- | --- | --- |
| 라이선스 | `MIT OR Apache-2.0` | 독점 상용 |
| 모델 | 5개 역할에서 로컬/클라우드 모델 자유 교체 | OpenAI 모델 전용 |
| 플랫폼 | Linux(X11 및 Wayland), macOS, Windows | macOS·Windows ChatGPT 앱(Linux 없음) |
| 인터페이스 | 8개 언어 TUI, 18/19 CLI(`--json`), MCP, `agent_shell` | 일반 데스크톱 앱 UI |
| 배포 | 단일 바이너리(`<= 21 MiB`), 자체 키/로컬 | 구독 플랜(날짜별 페이지 참고) |

날짜별 가격·지역 제한·비교: [비교](https://deskdive.dev/openai-skydive-alternative/) · [비용 계산](https://deskdive.dev/skydive-cost-math/) · [EEA/UK/CH](https://deskdive.dev/openai-skydive-alternative-eu-uk/).

---

## 자주 묻는 질문

- **GPU나 유료 API 키가 필요한가요?** 아니요. `self-check`, `doctor`, 기본 `motor`/`verify`는 CUDA가 필요 없으며 `Ollama`로 오프라인 실행됩니다.
- **기존 코딩 Agent를 대체하나요?** 아니요. 기존 설정을 유지하며 `deskdive mcp`를 연결하거나 설치된 CLI를 실행합니다(`dsh`는 `connect dsh` 없음, `cline`은 `desktop = "off"`).
- **Wayland, macOS, Windows 지원 범위는?** X11 전체 지원, Wayland 캡처 전용, macOS·Windows 네이티브 지원(미측정 항목: [docs/benchmarks.md](../../docs/benchmarks.md)).
- **어떤 데이터가 기기 밖으로 나가나요?** `127.0.0.1`, `::1`, `localhost`만 기기 안에 남습니다. 상세: [what-leaves-your-computer](https://deskdive.dev/what-leaves-your-computer/).
- **MCP가 Confirm을 대신 누를 수 있나요?** 아니요. 로컬 HUD 클릭이 필수입니다. `Unattended`는 로컬 시작 전용이며 차단 규칙과 보호 입력은 유지됩니다.
- **공식 바이너리는 어떻게 검증하나요?** GitHub Releases 또는 `deskdive.dev`에서 받아 `SHA256SUMS`를 대조하세요: [SECURITY.md](../../SECURITY.md#current-signing-and-audit-status).

---

## 문서 및 커뮤니티

- **가이드**: [Architecture](../../docs/architecture.md) · [Configuration](../../docs/configuration.md) · [CLI &amp; TUI](../../docs/cli-and-tui.md) · [Host Protocol](../../docs/host-protocol.md) · [Realtime](../../docs/realtime.md) · [Session Events](../../docs/session-events.md) · [Benchmarks](../../docs/benchmarks.md) · [macOS](../../docs/macos.md) · [Windows](../../docs/windows.md) · [Wayland &amp; X11](../../docs/wayland.md)
- **웹 및 AI**: [deskdive.dev](https://deskdive.dev/ko/) · [v0.5.0 Note](https://deskdive.dev/notes/v0-5-architecture/ko/) · [Privacy](https://deskdive.dev/what-leaves-your-computer/) · [`latest.json`](https://deskdive.dev/latest.json) · [`llms.txt`](https://deskdive.dev/llms.txt) · [`SKILL.md`](../../skills/deskdive/SKILL.md)
- **커뮤니티**: [Discussions](https://github.com/lymvista/DeskDive/discussions) · [CONTRIBUTING.md](../../CONTRIBUTING.md) · [GOVERNANCE.md](../../GOVERNANCE.md) · [CODE_OF_CONDUCT.md](../../CODE_OF_CONDUCT.md) · [ACCESSIBILITY.md](../../ACCESSIBILITY.md) · [SECURITY.md](../../SECURITY.md#current-signing-and-audit-status) · [NOTICE](../../NOTICE) · [`MIT`](../../LICENSE-MIT) OR [`Apache-2.0`](../../LICENSE-APACHE)
