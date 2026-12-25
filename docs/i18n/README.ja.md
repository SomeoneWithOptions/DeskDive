<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../../assets/deskdive-logo-dark.png">
  <source media="(prefers-color-scheme: light)" srcset="../../assets/deskdive-logo-light.png">
  <img alt="DeskDive" src="../../assets/deskdive-logo-light.png" width="300">
</picture>

# DeskDive

**Linux・macOS・Windows 上であらゆる AI モデルやコーディング Agent にネイティブなデスクトップ操作を与えます。**
**単一の精簡 Rust バイナリ（`<= 21 MiB`）。モデル自由。物理入力で一時停止、確認カードは MCP から操作不可。**

<sub>v0.4 からの更新は <a href="https://deskdive.dev/notes/v0-5-architecture/ja/">v0.5.0 アーキテクチャ解説</a>を参照してください。</sub>

<p>
  <a href="../../README.md">English</a> |
  <a href="../../README.zh-CN.md">简体中文</a> |
  <a href="../../docs/i18n/README.de.md">Deutsch</a> |
  <strong>日本語</strong> |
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
  <a href="https://deskdive.dev/ja/"><img alt="deskdive.dev" src="https://img.shields.io/badge/deskdive.dev-D94E28?style=flat-square"></a>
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

<p><sub><strong>公式サイト・公式ダウンロード：</strong><a href="https://deskdive.dev/">deskdive.dev</a> と <a href="https://github.com/lymvista/DeskDive/releases">GitHub Releases</a>。</sub></p>

<img alt="Google Chrome と Excalidraw を操作する DeskDive：HUD 除外、ローカル確認、即時停止" src="../../assets/deskdive-demo.gif" width="880">

<sub>X11 実動デモ：HUD はフレームから除外され、リセットはローカルの <code>Confirm action?</code> で停止。Stop は <code>10.74 ms</code>、Cancel は <code>15.89 ms</code>。</sub>

</div>

- **人間の入力を自動操作より優先。** マウスやキーボードに触れると一時停止し、押下中のキーを解放します。`Confirm` はローカル操作が必須で、MCP からは承認できません。
- **ブラウザ不要のネイティブ常駐プロセス。** `MIT-SHM`・`ScreenShot2`・`ScreenCaptureKit`・`Win32` に直接接続し、デフォルト構成で CUDA は不要です。
- **既存 Agent への組み込みも単体実行も可能。** stdio MCP で 6 ホストに接続するほか、導入済み前景 CLI の起動や `Ollama` でのオフライン実行にも対応します。

---

## クイックスタート

### コーディング Agent でセットアップ（推奨）

以下を Claude Code、Codex、OpenCode、Cursor、Antigravity、または GitHub Copilot CLI に貼り付けます（`npx skills add lymvista/DeskDive` も可）：

```text
Read https://raw.githubusercontent.com/lymvista/DeskDive/main/skills/deskdive/SKILL.md and set up DeskDive for me. Install the binary, run `deskdive self-check` and `deskdive doctor --json`, and register it with `deskdive connect <claude-code|codex|opencode|cursor|antigravity|github-copilot>` without changing existing providers or environment variables.
```

### 直接インストールして確認（API キー不要）

```sh
# Linux または macOS（Linux 配布物には Wayland 対応を同梱）
curl -fsSL https://deskdive.dev/install.sh | sh
# ソースからビルド（v0.5.1、Rust 1.89+、Linux は --features wayland を付与）
cargo install --locked --git https://github.com/lymvista/DeskDive
```

```powershell
# Windows（PowerShell）
irm https://deskdive.dev/install.ps1 | iex
```

API キー設定前に状態を確認します（`self-check` は完全オフライン、`doctor` は設定済みエンドポイントを検査）：

```sh
deskdive self-check
deskdive doctor --json
```

<details>
<summary>v0.5.1 直リンクアーカイブ・SHA256SUMS 検証・初回起動メモ</summary>

| プラットフォーム | アーカイブ（`SHA256SUMS` 同梱） | ターゲット |
| --- | --- | --- |
| Windows x64 | [`deskdive-x86_64-pc-windows-msvc.zip`](https://github.com/lymvista/DeskDive/releases/download/v0.5.1/deskdive-x86_64-pc-windows-msvc.zip) | `x86_64-pc-windows-msvc` |
| macOS Apple Silicon | [`deskdive-aarch64-apple-darwin.tar.gz`](https://github.com/lymvista/DeskDive/releases/download/v0.5.1/deskdive-aarch64-apple-darwin.tar.gz) | `aarch64-apple-darwin` |
| macOS Intel | [`deskdive-x86_64-apple-darwin.tar.gz`](https://github.com/lymvista/DeskDive/releases/download/v0.5.1/deskdive-x86_64-apple-darwin.tar.gz) | `x86_64-apple-darwin` |
| Linux x86_64 | [`deskdive-x86_64-unknown-linux-gnu.tar.gz`](https://github.com/lymvista/DeskDive/releases/download/v0.5.1/deskdive-x86_64-unknown-linux-gnu.tar.gz) | `x86_64-unknown-linux-gnu` |
| Linux ARM64 | [`deskdive-aarch64-unknown-linux-gnu.tar.gz`](https://github.com/lymvista/DeskDive/releases/download/v0.5.1/deskdive-aarch64-unknown-linux-gnu.tar.gz) | `aarch64-unknown-linux-gnu` |

- **Windows**：正式署名の準備中は GitHub Actions ビルドをチェックサム付きで配布します。照合先： [`SHA256SUMS`](https://github.com/lymvista/DeskDive/releases/download/v0.5.1/SHA256SUMS)
- **macOS**：未署名・未公証です。照合後に `xattr -d com.apple.quarantine "$(command -v deskdive)"` を実行し、画面収録とアクセシビリティを許可してください。 [docs/macos.md](../../docs/macos.md)
- **Linux X11 / Wayland**：`--features wayland` 同梱、`GLIBC 2.39`（Ubuntu 24.04）基準。KDE Plasma は初回のみ `deskdive register` が必要です。 [docs/wayland.md](../../docs/wayland.md)
- 公式配布は GitHub Releases と `deskdive.dev` のみです。署名状況： [SECURITY.md](../../SECURITY.md#current-signing-and-audit-status)

</details>

### 4 つの使い方

![コーディング Agent と DeskDive を接続する 2 つの方向：stdio MCP と前景 CLI 起動](../../assets/deskdive-agent-flow.png)

1. **既存コーディング Agent に MCP でデスクトップ操作を追加**：`deskdive connect claude-code`（ほか `codex`、`opencode`、`cursor`、`antigravity`、`github-copilot`；6 ツール、最大 12 ステップの `workflow_v1`）。
2. **DeskDive から導入済み前景 Agent を起動**：`agent_shell` で 14 種のプリセットと `custom` を利用可能（各 CLI の認証を保持、`dsh` は `connect dsh` なし、`cline` は `desktop = "off"` 必須）。
3. **ローカル Ollama でオフライン実行**：`brain` を `http://127.0.0.1:11434` に向け、`max_session_micro_usd = 0` で従量課金の外部呼び出しを遮断し、既定のローカル `motor`/`verify` を維持（[ローカル設定](https://deskdive.dev/local-first/) · [コスト上限](https://deskdive.dev/skydive-cost-math/)）。
4. **音声・注釈・Guide モード**：画面上で対象を強調表示するだけでクリックは行いません（モード切替前は入力を注入しません）。

| モード / ポリシー | 動作 | 境界 |
| --- | --- | --- |
| `Standard` | 高リスク操作でローカル HUD `Confirm` を表示 | 既定値；MCP から承認不可 |
| `Reduced` | 通常編集の確認を省略 | 明示ルール・拒否設定・保護入力は維持 |
| `Unattended` | 組み込みの高影響確認も省略 | ローカル起動時のみ；一時停止で `Standard` に復帰 |
| `Guide` | 観測と画面注釈のみ | モード切替まで入力注入なし |
| `Watch` | 受動的な条件監視（既定オフ） | 通常の一時停止で `Watch`/録画は継続し得る |

---

## 4 つのデスクトップ環境での検証結果

`acc5e6b` 参照ビルドは **`14.3-18.1 MiB`**（上限 `21 MiB`、`Cargo.lock` `392` パッケージ；Windows 公式は `msvc`、下表 `15.191 MiB` は GNU 参照値）。

| 環境 | 参考サイズ | 実測ハイライト | 対応範囲 |
| --- | --- | --- | --- |
| **Linux X11** | `17.182 MiB` | `5.74 ms` 1080p 取得、`10.74 ms` Stop、`2,791/0/12`（`X11 :98`、`066d12e`） | 取得・入力・HUD・Confirm 全対応 |
| **Linux Wayland** | `18.057 MiB` | KWin `ScreenShot2` `21.24 ms`、Sway `1.0 <-> 1.5` | 取得のみ；入力と `evdev` は実機待ち |
| **macOS ARM64** | `14.342 MiB` | `5.57-10.63 ms p50` 解放、M4 Vision OCR `60.7 ms` | ScreenCaptureKit 縮小；USB HID 未測 |
| **Windows x64** | `15.191 MiB`（GNU 参照） | `2.57 ms` QMP Esc、`69.09 ms` UIA FocusedEntry | WGC/GDI 比較 `unmeasured`；配布は `msvc` |

全 6 ビルドと未検証項目：[docs/benchmarks.md](../../docs/benchmarks.md) · [inside-deskdive](https://deskdive.dev/inside-deskdive/)。

---

## アーキテクチャ

![DeskDive の 4 層アーキテクチャ](../../assets/deskdive-how-it-works.png)

安全機構をモデル外に置く 4 層構成です。入口（`ui`、`mcp`、`agent_shell`、CLI、HUD）、単一ライター常駐サービス（`0700` 配下の `0600` Unix socket または SID 限定 Named Pipe）＋ `PolicyGate`、5 役割ルーターと `workflow_v1`、4 つのネイティブバックエンドと任意の `ExternalSurface` / `Frame Tap`。[docs/architecture.md](../../docs/architecture.md) を参照。

---

## 安全性と外部送信境界

| コマンド / モード | 外部へ送信される内容 | 送信先 |
| --- | --- | --- |
| `deskdive self-check` | なし（完全オフライン検証） | ローカル |
| `doctor` / `doctor --auth` | プローブ / 認証付き HTTP カタログと WS 接続（メディアなし） | 設定済み先 |
| ローカル `Ollama`（`127.0.0.1`） | 端末外へ送信なし（LAN は外部送信） | ループバック |
| クラウド HTTP / Realtime API | HUD 除外フレーム、プロンプト、任意の音声 | 設定済み URL |

組み込みテレメトリやクラッシュ送信はありません。詳細：[SECURITY.md](../../SECURITY.md) · [what-leaves-your-computer](https://deskdive.dev/what-leaves-your-computer/)。

---

## DeskDive vs OpenAI Skydive

![DeskDive の実測ビルドとプラットフォーム時間](../../assets/deskdive-benchmarks.png)

| 項目 | DeskDive | OpenAI Skydive |
| --- | --- | --- |
| ライセンス | `MIT OR Apache-2.0` | プロプライエタリ |
| モデル | 5 役割でローカル/クラウドモデルを自由選択 | OpenAI モデルのみ |
| 対応 OS | Linux（X11・Wayland）、macOS、Windows | macOS・Windows ChatGPT アプリ（Linux なし） |
| インターフェース | 8 言語 TUI、18/19 CLI（`--json`）、MCP、`agent_shell` | コンシューマー向け UI |
| 配布形態 | 単一バイナリ（`<= 21 MiB`）、自前キー/ローカル | サブスクリプション（日付付きページ参照） |

日付付き比較・費用・地域制限：[比較](https://deskdive.dev/openai-skydive-alternative/) · [コスト計算](https://deskdive.dev/skydive-cost-math/) · [EEA/UK/CH](https://deskdive.dev/openai-skydive-alternative-eu-uk/)。

---

## よくある質問

- **GPU や有料 API キーは必須ですか？** いいえ。`self-check`・`doctor`・既定の `motor`/`verify` は CUDA 不要で、`Ollama` はローカルで動作します。
- **既存のコーディング Agent を置き換えますか？** いいえ。既存設定を保ったまま `deskdive mcp` を接続でき、導入済み CLI も起動できます（`dsh` は `connect dsh` なし、`cline` は `desktop = "off"`）。
- **Wayland・macOS・Windows の対応状況は？** X11 は全機能、Wayland は取得のみ、macOS・Windows はネイティブ対応（制限は [docs/benchmarks.md](../../docs/benchmarks.md)）。
- **どのデータが外部へ出ますか？** 端末内に留まるのは `127.0.0.1`・`::1`・`localhost` のみです。詳細：[what-leaves-your-computer](https://deskdive.dev/what-leaves-your-computer/)。
- **MCP から Confirm を承認できますか？** できません。ローカル HUD クリックが必須です。`Unattended` はローカル起動時限定で、拒否ルールや保護入力は維持されます。
- **公式バイナリの検証方法は？** GitHub Releases または `deskdive.dev` から取得し `SHA256SUMS` を確認してください。[SECURITY.md](../../SECURITY.md#current-signing-and-audit-status)

---

## ドキュメントとコミュニティ

- **ガイド**：[Architecture](../../docs/architecture.md) · [Configuration](../../docs/configuration.md) · [CLI &amp; TUI](../../docs/cli-and-tui.md) · [Host Protocol](../../docs/host-protocol.md) · [Realtime](../../docs/realtime.md) · [Session Events](../../docs/session-events.md) · [Benchmarks](../../docs/benchmarks.md) · [macOS](../../docs/macos.md) · [Windows](../../docs/windows.md) · [Wayland &amp; X11](../../docs/wayland.md)
- **Web と AI**：[deskdive.dev](https://deskdive.dev/ja/) · [v0.5.0 Note](https://deskdive.dev/notes/v0-5-architecture/ja/) · [Privacy](https://deskdive.dev/what-leaves-your-computer/) · [`latest.json`](https://deskdive.dev/latest.json) · [`llms.txt`](https://deskdive.dev/llms.txt) · [`SKILL.md`](../../skills/deskdive/SKILL.md)
- **コミュニティ**：[Discussions](https://github.com/lymvista/DeskDive/discussions) · [CONTRIBUTING.md](../../CONTRIBUTING.md) · [GOVERNANCE.md](../../GOVERNANCE.md) · [CODE_OF_CONDUCT.md](../../CODE_OF_CONDUCT.md) · [ACCESSIBILITY.md](../../ACCESSIBILITY.md) · [SECURITY.md](../../SECURITY.md#current-signing-and-audit-status) · [NOTICE](../../NOTICE) · [`MIT`](../../LICENSE-MIT) OR [`Apache-2.0`](../../LICENSE-APACHE)
