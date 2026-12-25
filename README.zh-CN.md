<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/deskdive-logo-dark.png">
  <source media="(prefers-color-scheme: light)" srcset="assets/deskdive-logo-light.png">
  <img alt="DeskDive" src="assets/deskdive-logo-light.png" width="300">
</picture>

# DeskDive

**让任何 AI 模型或编程 Agent 在 Linux、macOS 和 Windows 上拥有原生桌面视觉与操控能力。**
**单个精简 Rust 二进制（`<= 21 MiB`）。任意模型。物理键鼠可暂停执行，高风险确认仅限本机桌面点击。**

<sub>从 v0.4 升级？请阅读 <a href="https://deskdive.dev/notes/v0-5-architecture/zh-cn/">v0.5.0 架构与升级说明</a>。</sub>

<p>
  <a href="README.md">English</a> |
  <strong>简体中文</strong> |
  <a href="docs/i18n/README.de.md">Deutsch</a> |
  <a href="docs/i18n/README.ja.md">日本語</a> |
  <a href="docs/i18n/README.ko.md">한국어</a> |
  <a href="docs/i18n/README.es.md">Español</a> |
  <a href="docs/i18n/README.pt-BR.md">Português</a> |
  <a href="docs/i18n/README.ru.md">Русский</a>
</p>

<p>
  <a href="https://github.com/lymvista/DeskDive/stargazers"><img alt="GitHub Stars" src="https://img.shields.io/github/stars/lymvista/DeskDive?style=flat-square&amp;color=D94E28"></a>
  <a href="https://github.com/lymvista/DeskDive/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/lymvista/DeskDive/actions/workflows/ci.yml/badge.svg"></a>
  <a href="Cargo.toml"><img alt="Rust" src="https://img.shields.io/badge/Rust-111214?style=flat-square&amp;logo=rust&amp;logoColor=white"></a>
  <a href="LICENSE-MIT"><img alt="MIT / Apache-2.0" src="https://img.shields.io/badge/MIT%20%2F%20Apache--2.0-111214?style=flat-square"></a>
  <a href="https://deskdive.dev/"><img alt="Linux · macOS · Windows" src="https://img.shields.io/badge/Linux%20%C2%B7%20macOS%20%C2%B7%20Windows-262B36?style=flat-square"></a>
  <a href="https://deskdive.dev/zh/"><img alt="deskdive.dev" src="https://img.shields.io/badge/deskdive.dev-D94E28?style=flat-square"></a>
</p>
<p>
  <a href="https://deskdive.dev/mcp-coding-agents/"><img alt="MCP" src="https://img.shields.io/badge/MCP-D94E28?style=flat-square"></a>
  <a href="skills/deskdive/SKILL.md"><img alt="Claude Code" src="https://img.shields.io/badge/Claude%20Code-1F242D?style=flat-square&amp;logo=anthropic&amp;logoColor=white"></a>
  <a href="skills/deskdive/SKILL.md"><img alt="Codex" src="https://img.shields.io/badge/Codex-1F242D?style=flat-square"></a>
  <a href="skills/deskdive/SKILL.md"><img alt="Cursor" src="https://img.shields.io/badge/Cursor-1F242D?style=flat-square"></a>
  <a href="skills/deskdive/SKILL.md"><img alt="OpenCode" src="https://img.shields.io/badge/OpenCode-1F242D?style=flat-square"></a>
  <a href="skills/deskdive/SKILL.md"><img alt="Copilot" src="https://img.shields.io/badge/Copilot-1F242D?style=flat-square&amp;logo=githubcopilot&amp;logoColor=white"></a>
  <a href="skills/deskdive/SKILL.md"><img alt="Antigravity" src="https://img.shields.io/badge/Antigravity-1F242D?style=flat-square"></a>
  <a href="docs/configuration.md"><img alt="Ollama" src="https://img.shields.io/badge/Ollama-1F242D?style=flat-square&amp;logo=ollama&amp;logoColor=white"></a>
  <a href="docs/configuration.md"><img alt="DeepSeek" src="https://img.shields.io/badge/DeepSeek-1F242D?style=flat-square"></a>
  <a href="docs/configuration.md"><img alt="Gemini" src="https://img.shields.io/badge/Gemini-1F242D?style=flat-square&amp;logo=googlegemini&amp;logoColor=white"></a>
</p>

<p><sub><strong>唯一官方网站与下载源：</strong><a href="https://deskdive.dev/">deskdive.dev</a> 与 <a href="https://github.com/lymvista/DeskDive/releases">GitHub Releases</a>。<code>deskdive.org</code> 为非官方第三方网站，与 DeskDive 无关联。</sub></p>

<img alt="DeskDive 在 Google Chrome 与 Excalidraw 中运行：悬浮 HUD 排除、本机 Confirm 确认与即时停止" src="assets/deskdive-demo.gif" width="880">

<sub>X11 实跑演示：悬浮 HUD 不进入截图帧，清空画布停在本机 <code>Confirm action?</code> 卡片，Stop 确认 <code>10.74 ms</code>，Cancel 确认 <code>15.89 ms</code>。</sub>

</div>

- **人工操作优先于常规自动执行。** 移动物理鼠标或按键即可暂停执行并释放按住的键位；内置 `Confirm` 确认卡只能在本机桌面点击，外部 MCP 客户端无法批准或绕过。
- **原生系统守护进程，无浏览器壳体。** 直连 `MIT-SHM`、`ScreenShot2`、`ScreenCaptureKit` 与 `Win32`，悬浮 HUD 自动排除出截图帧，默认配置不依赖 CUDA。
- **双向融入现有工作流，也能独立运行。** 既可通过 stdio MCP 接入 6 款编程 Agent，也可由 DeskDive 拉起本机已装前景 Agent CLI，或用本地 `Ollama` 离线运行。

---

## 快速开始

### 通过编程 Agent 一键配置（推荐）

把下面这段话直接发给 Claude Code、Codex、OpenCode、Cursor、Antigravity 或 GitHub Copilot CLI（也可运行 `npx skills add lymvista/DeskDive`）：

```text
Read https://raw.githubusercontent.com/lymvista/DeskDive/main/skills/deskdive/SKILL.md and set up DeskDive for me. Install the binary, run `deskdive self-check` and `deskdive doctor --json`, and register it with `deskdive connect <claude-code|codex|opencode|cursor|antigravity|github-copilot>` without changing existing providers or environment variables.
```

### 直接安装并验机（无需 API Key）

```sh
# Linux 或 macOS（Linux 发行包内置 Wayland 支持）
curl -fsSL https://deskdive.dev/install.sh | sh
# 从源码构建（v0.5.1，Rust 1.89+；Linux 可加 --features wayland）
cargo install --locked --git https://github.com/lymvista/DeskDive
```

```powershell
# Windows（PowerShell）
irm https://deskdive.dev/install.ps1 | iex
```

填入任何 API Key 前先检查本机环境（`self-check` 纯离线；`doctor` 会探测已配置端点）：

```sh
deskdive self-check
deskdive doctor --json
```

<details>
<summary>v0.5.1 官方直链归档、SHA256SUMS 校验与各系统首启说明</summary>

| 平台 | 归档包（旁附 `SHA256SUMS`） | 目标三元组 |
| --- | --- | --- |
| Windows x64 | [`deskdive-x86_64-pc-windows-msvc.zip`](https://github.com/lymvista/DeskDive/releases/download/v0.5.1/deskdive-x86_64-pc-windows-msvc.zip) | `x86_64-pc-windows-msvc` |
| macOS Apple Silicon | [`deskdive-aarch64-apple-darwin.tar.gz`](https://github.com/lymvista/DeskDive/releases/download/v0.5.1/deskdive-aarch64-apple-darwin.tar.gz) | `aarch64-apple-darwin` |
| macOS Intel | [`deskdive-x86_64-apple-darwin.tar.gz`](https://github.com/lymvista/DeskDive/releases/download/v0.5.1/deskdive-x86_64-apple-darwin.tar.gz) | `x86_64-apple-darwin` |
| Linux x86_64 | [`deskdive-x86_64-unknown-linux-gnu.tar.gz`](https://github.com/lymvista/DeskDive/releases/download/v0.5.1/deskdive-x86_64-unknown-linux-gnu.tar.gz) | `x86_64-unknown-linux-gnu` |
| Linux ARM64 | [`deskdive-aarch64-unknown-linux-gnu.tar.gz`](https://github.com/lymvista/DeskDive/releases/download/v0.5.1/deskdive-aarch64-unknown-linux-gnu.tar.gz) | `aarch64-unknown-linux-gnu` |

- **Windows**：正式签名流程推进期间，官方包由 GitHub Actions 构建并通过校验和分发，请核对 [`SHA256SUMS`](https://github.com/lymvista/DeskDive/releases/download/v0.5.1/SHA256SUMS)
- **macOS**：暂未签名和公证。核对校验和后执行 `xattr -d com.apple.quarantine "$(command -v deskdive)"`，再授予屏幕录制与辅助功能权限。 [docs/macos.md](docs/macos.md)
- **Linux X11 / Wayland**：内置 `--features wayland`，基线 `GLIBC 2.39`（Ubuntu 24.04）。KDE Plasma 用户首次需运行一次 `deskdive register`。 [docs/wayland.md](docs/wayland.md)
- 官方下载仅限 GitHub Releases 与 `deskdive.dev`。签名现状： [SECURITY.md](SECURITY.md#current-signing-and-audit-status)

</details>

### 四种常用跑法

![DeskDive 双向接入编程 Agent 示意图：外部宿主经 stdio MCP 调用 vs DeskDive 拉起本机前景 CLI](assets/deskdive-agent-flow.png)

1. **给现有编程 Agent 加上桌面工具（MCP）**：`deskdive connect claude-code`（也支持 `codex`、`opencode`、`cursor`、`antigravity`、`github-copilot`；共 6 个 stdio 工具，`workflow_v1` 最多 12 步且逐步准入）。
2. **由 DeskDive 拉起本机前景 Agent CLI**：在 `agent_shell` 配置 14 款命名预设或 `custom`（各 CLI 保留自身账号与权限；`dsh` 无 `connect dsh` 命令，走预设或手动 stdio MCP；`cline` 必须设 `desktop = "off"`）。
3. **本地 Ollama 离线零成本运行**：把 `brain` 指向 `http://127.0.0.1:11434`，设 `max_session_micro_usd = 0` 禁止计费云端请求，保持默认本地 `motor`/`verify`（[离线配置](https://deskdive.dev/local-first/) · [成本与预算上限](https://deskdive.dev/skydive-cost-math/)）。
4. **实时语音、标注或 Guide 引导模式**：只在屏幕上高亮提示，绝不自动点击（切换模式前不会执行输入）。

| 模式 / 策略 | 行为 | 边界说明 |
| --- | --- | --- |
| `Standard` | 高风险步骤弹出本机 HUD `Confirm` | 默认档位；MCP 无法代替点击确认 |
| `Reduced` | 常规编辑跳过确认提示 | 显式规则、拒绝列表与受保护输入仍生效 |
| `Unattended` | 连同内置高影响提示一并跳过 | 仅限本机启动时选定；暂停后回退为 `Standard` |
| `Guide` | 只做观察与屏幕标注 | 不注入任何键鼠操作 |
| `Watch` | 被动条件监测（默认关闭） | 普通暂停可能保留 `Watch`/录屏，需显式停止 |

---

## 四大桌面环境实测汇总

`acc5e6b` 精简参考构建介于 **`14.3-18.1 MiB`**，全部低于 `21 MiB` 上限（`Cargo.lock` 共 `392` 个包；Windows 官方发行包为 `msvc`，下表 `15.191 MiB` 为 GNU 参考构建）。

| 环境 | 参考体积 | 核心实测 | 当前范围 |
| --- | --- | --- | --- |
| **Linux X11** | `17.182 MiB` | `5.74 ms` 1080p 截图，`10.74 ms` 停止确认，`2,791/0/12`（`X11 :98`，`066d12e`） | 采集、操控、HUD、本机 Confirm 全量可用 |
| **Linux Wayland** | `18.057 MiB` | KWin `ScreenShot2` `21.24 ms`，Sway `1.0 <-> 1.5` 缩放 | 仅采集；原生操控与 `evdev` 待真机验证 |
| **macOS ARM64** | `14.342 MiB` | `5.57-10.63 ms p50` 接管释放，M4 Vision OCR `60.7 ms` | 原生 ScreenCaptureKit 缩放；USB HID 待测 |
| **Windows x64** | `15.191 MiB`（GNU 参考） | `2.57 ms` QMP Esc 释放，`69.09 ms` UIA FocusedEntry | WGC 与 GDI 对比 `unmeasured`；发行包为 `msvc` |

完整 6 构建明细、增量与未测硬件限制见 [docs/benchmarks.md](docs/benchmarks.md) 与 [inside-deskdive](https://deskdive.dev/inside-deskdive/)。

---

## 架构总览

![DeskDive 四层架构图](assets/deskdive-how-it-works.png)

四层设计把安全门留在模型之外：入口层（`ui`、`mcp`、`agent_shell`、CLI、HUD）、单写者守护进程（`0700` 目录下 `0600` Unix socket 或 SID 锁定命名管道）+ `PolicyGate` + 本机 `Confirm`、带逐步准入的 `workflow_v1` 与 5 角色路由，以及 4 个原生后端与可选 `ExternalSurface` / `Frame Tap`。详见 [docs/architecture.md](docs/architecture.md)。

---

## 安全与外发数据边界

| 命令 / 模式 | 离开本机的数据 | 去向 |
| --- | --- | --- |
| `deskdive self-check` | 无（严格离线本地检查） | 本机 |
| `doctor` / `doctor --auth` | 无鉴权探测 / 鉴权 HTTP 目录与 WS 握手（不含媒体） | 已配置端点 |
| 本地 `Ollama`（`127.0.0.1`） | 不离开本机（注意局域网地址会离开本机） | 回环 `127.0.0.1` |
| 云端 HTTP / 实时 API | 排除 HUD 后的帧、提示词与可选麦克风音频 | 已配置服务商 URL |

无内置统计分析或崩溃上报。完整数据流、`zeroize` 边界与日志说明见 [SECURITY.md](SECURITY.md) 与 [what-leaves-your-computer](https://deskdive.dev/what-leaves-your-computer/)。

---

## DeskDive 与 OpenAI Skydive 对比

![DeskDive 实测构建与平台耗时](assets/deskdive-benchmarks.png)

| 维度 | DeskDive | OpenAI Skydive |
| --- | --- | --- |
| 许可证 | `MIT OR Apache-2.0` | 闭源商业产品 |
| 模型支持 | 5 个角色任意替换本地或云端模型 | 仅限 OpenAI 模型 |
| 平台覆盖 | Linux（X11 与 Wayland）、macOS、Windows | macOS 与 Windows ChatGPT 客户端（无 Linux） |
| 交互接口 | 8 语种 TUI、18/19 条 CLI（`--json`）、MCP、`agent_shell` | 消费端桌面应用界面 |
| 分发方式 | 单二进制（`<= 21 MiB`），自带 Key 或本地运行 | 订阅制方案（详见带日期专题页） |

带日期的价格测算、地区限制与取舍分析：[对比页](https://deskdive.dev/openai-skydive-alternative/) · [成本测算](https://deskdive.dev/skydive-cost-math/) · [EEA/UK/CH](https://deskdive.dev/openai-skydive-alternative-eu-uk/)。

---

## 常见问题

- **必须有显卡或付费 API Key 吗？** 不用。`self-check`、`doctor` 及默认 `motor`/`verify` 不需要 CUDA；本地 `Ollama` 可离线运行。
- **会替换我现有的编程 Agent 吗？** 不会。宿主拉起 `deskdive mcp` 时保留原有配置；DeskDive 也可拉起已装 CLI（`dsh` 无 `connect dsh` 命令；`cline` 需 `desktop = "off"`）。
- **Wayland、macOS 和 Windows 目前支持到哪一步？** X11 全功能；Wayland 原生操控待真机验证；macOS 与 Windows 原生运行，未测项均列在 [docs/benchmarks.md](docs/benchmarks.md)。
- **哪些数据会离开本机？** 仅 `127.0.0.1`、`::1` 与 `localhost` 留在本机；局域网和云端地址会收到已配置的数据。详见 [what-leaves-your-computer](https://deskdive.dev/what-leaves-your-computer/)。
- **MCP 能代替我点 Confirm 或绕过限制吗？** 不能。`Confirm` 必须在本机桌面点击；`Unattended` 仅在本机启动时开启且只跳过内置高影响提示，拒绝规则与受保护输入依然有效。
- **怎么核验官方安装包？** 仅从 GitHub Releases 或 `deskdive.dev` 下载并核对 `SHA256SUMS`。当前签名披露见 [SECURITY.md](SECURITY.md#current-signing-and-audit-status)。

---

## 文档与社区

- **技术指南**：[Architecture](docs/architecture.md) · [Configuration](docs/configuration.md) · [CLI &amp; TUI](docs/cli-and-tui.md) · [Host Protocol](docs/host-protocol.md) · [Realtime](docs/realtime.md) · [Session Events](docs/session-events.md) · [Benchmarks](docs/benchmarks.md) · [macOS](docs/macos.md) · [Windows](docs/windows.md) · [Wayland &amp; X11](docs/wayland.md)
- **网站与 AI 索引**：[deskdive.dev](https://deskdive.dev/zh/) · [v0.5.0 Note](https://deskdive.dev/notes/v0-5-architecture/zh-cn/) · [Privacy](https://deskdive.dev/what-leaves-your-computer/) · [`latest.json`](https://deskdive.dev/latest.json) · [`llms.txt`](https://deskdive.dev/llms.txt) · [`SKILL.md`](skills/deskdive/SKILL.md)
- **社区与治理**：[Discussions](https://github.com/lymvista/DeskDive/discussions) · [CONTRIBUTING.md](CONTRIBUTING.md) · [GOVERNANCE.md](GOVERNANCE.md) · [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md) · [ACCESSIBILITY.md](ACCESSIBILITY.md) · [SECURITY.md](SECURITY.md#current-signing-and-audit-status) · [NOTICE](NOTICE) · [`MIT`](LICENSE-MIT) OR [`Apache-2.0`](LICENSE-APACHE)
