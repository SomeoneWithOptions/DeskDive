<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../../assets/deskdive-logo-dark.png">
  <source media="(prefers-color-scheme: light)" srcset="../../assets/deskdive-logo-light.png">
  <img alt="DeskDive" src="../../assets/deskdive-logo-light.png" width="300">
</picture>

# DeskDive

**Дайте любой ИИ-модели или coding-агенту нативное управление рабочим столом на Linux, macOS и Windows.**
**Один компактный бинарник Rust (`<= 21 MiB`). Любая модель. Физический ввод ставит на паузу, Confirm недоступен через MCP.**

<sub>Обновляетесь с v0.4? Прочтите <a href="https://deskdive.dev/notes/v0-5-architecture/ru/">заметку об архитектуре и обновлении v0.5.0</a>.</sub>

<p>
  <a href="../../README.md">English</a> |
  <a href="../../README.zh-CN.md">简体中文</a> |
  <a href="../../docs/i18n/README.de.md">Deutsch</a> |
  <a href="../../docs/i18n/README.ja.md">日本語</a> |
  <a href="../../docs/i18n/README.ko.md">한국어</a> |
  <a href="../../docs/i18n/README.es.md">Español</a> |
  <a href="../../docs/i18n/README.pt-BR.md">Português</a> |
  <strong>Русский</strong>
</p>

<p>
  <a href="https://github.com/lymvista/DeskDive/stargazers"><img alt="GitHub Stars" src="https://img.shields.io/github/stars/lymvista/DeskDive?style=flat-square&amp;color=D94E28"></a>
  <a href="https://github.com/lymvista/DeskDive/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/lymvista/DeskDive/actions/workflows/ci.yml/badge.svg"></a>
  <a href="../../Cargo.toml"><img alt="Rust" src="https://img.shields.io/badge/Rust-111214?style=flat-square&amp;logo=rust&amp;logoColor=white"></a>
  <a href="../../LICENSE-MIT"><img alt="MIT / Apache-2.0" src="https://img.shields.io/badge/MIT%20%2F%20Apache--2.0-111214?style=flat-square"></a>
  <a href="https://deskdive.dev/"><img alt="Linux · macOS · Windows" src="https://img.shields.io/badge/Linux%20%C2%B7%20macOS%20%C2%B7%20Windows-262B36?style=flat-square"></a>
  <a href="https://deskdive.dev/ru/"><img alt="deskdive.dev" src="https://img.shields.io/badge/deskdive.dev-D94E28?style=flat-square"></a>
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

<p><sub><strong>Официальный сайт и загрузки:</strong> <a href="https://deskdive.dev/">deskdive.dev</a> и <a href="https://github.com/lymvista/DeskDive/releases">GitHub Releases</a>.</sub></p>

<img alt="DeskDive управляет Google Chrome и Excalidraw: исключение HUD, локальный Confirm и мгновенная остановка" src="../../assets/deskdive-demo.gif" width="880">

<sub>Запуск на X11: HUD исключён из кадров, сброс холста ждёт локальный <code>Confirm action?</code>, Stop за <code>10.74 ms</code>, Cancel за <code>15.89 ms</code>.</sub>

</div>

- **Физический ввод важнее автоматизации.** Движение мыши или нажатие клавиши ставит работу на паузу и отпускает зажатые клавиши. `Confirm` требует локального клика и недоступен через MCP.
- **Нативный демон без браузерного ядра.** Прямая работа с `MIT-SHM`, `ScreenShot2`, `ScreenCaptureKit` и `Win32`; CUDA по умолчанию не требуется.
- **С вашим агентом или автономно.** Подключается к 6 хостам по stdio MCP, запускает локальные CLI или работает офлайн через `Ollama`.

---

## Быстрый старт

### Настройка через coding-агент (рекомендуется)

Вставьте этот запрос в Claude Code, Codex, OpenCode, Cursor, Antigravity или GitHub Copilot CLI (или выполните `npx skills add lymvista/DeskDive`):

```text
Read https://raw.githubusercontent.com/lymvista/DeskDive/main/skills/deskdive/SKILL.md and set up DeskDive for me. Install the binary, run `deskdive self-check` and `deskdive doctor --json`, and register it with `deskdive connect <claude-code|codex|opencode|cursor|antigravity|github-copilot>` without changing existing providers or environment variables.
```

### Прямая установка и проверка (без API-ключей)

```sh
# Linux или macOS (архивы Linux включают поддержку Wayland)
curl -fsSL https://deskdive.dev/install.sh | sh
# Из исходников (v0.5.1, Rust 1.89+; для Linux добавьте --features wayland)
cargo install --locked --git https://github.com/lymvista/DeskDive
```

```powershell
# Windows (PowerShell)
irm https://deskdive.dev/install.ps1 | iex
```

Проверьте систему до ввода ключей (`self-check` строго офлайн; `doctor` проверяет настроенные эндпоинты):

```sh
deskdive self-check
deskdive doctor --json
```

<details>
<summary>Прямые архивы v0.5.1, проверка SHA256SUMS и заметки первого запуска</summary>

| Платформа | Архив (рядом `SHA256SUMS`) | Target triple |
| --- | --- | --- |
| Windows x64 | [`deskdive-x86_64-pc-windows-msvc.zip`](https://github.com/lymvista/DeskDive/releases/download/v0.5.1/deskdive-x86_64-pc-windows-msvc.zip) | `x86_64-pc-windows-msvc` |
| macOS Apple Silicon | [`deskdive-aarch64-apple-darwin.tar.gz`](https://github.com/lymvista/DeskDive/releases/download/v0.5.1/deskdive-aarch64-apple-darwin.tar.gz) | `aarch64-apple-darwin` |
| macOS Intel | [`deskdive-x86_64-apple-darwin.tar.gz`](https://github.com/lymvista/DeskDive/releases/download/v0.5.1/deskdive-x86_64-apple-darwin.tar.gz) | `x86_64-apple-darwin` |
| Linux x86_64 | [`deskdive-x86_64-unknown-linux-gnu.tar.gz`](https://github.com/lymvista/DeskDive/releases/download/v0.5.1/deskdive-x86_64-unknown-linux-gnu.tar.gz) | `x86_64-unknown-linux-gnu` |
| Linux ARM64 | [`deskdive-aarch64-unknown-linux-gnu.tar.gz`](https://github.com/lymvista/DeskDive/releases/download/v0.5.1/deskdive-aarch64-unknown-linux-gnu.tar.gz) | `aarch64-unknown-linux-gnu` |

- **Windows**: Пока настраивается рабочая подпись, сборки выходят из GitHub Actions с проверкой [`SHA256SUMS`](https://github.com/lymvista/DeskDive/releases/download/v0.5.1/SHA256SUMS)
- **macOS**: Пока без подписи и нотаризации. После проверки хеша выполните `xattr -d com.apple.quarantine "$(command -v deskdive)"` и выдайте права Запись экрана и Универсальный доступ. [docs/macos.md](../../docs/macos.md)
- **Linux X11 / Wayland**: Включает `--features wayland`, база `GLIBC 2.39` (Ubuntu 24.04). В KDE Plasma один раз запустите `deskdive register`. [docs/wayland.md](../../docs/wayland.md)
- Официальные загрузки только на GitHub Releases и `deskdive.dev`. Статус подписи: [SECURITY.md](../../SECURITY.md#current-signing-and-audit-status)

</details>

### Четыре сценария работы

![Два способа подключения coding-агентов к DeskDive: входящий stdio MCP и запуск локальных CLI](../../assets/deskdive-agent-flow.png)

1. **Инструменты рабочего стола для агента по MCP**: `deskdive connect claude-code` (также `codex`, `opencode`, `cursor`, `antigravity`, `github-copilot`; 6 инструментов, `workflow_v1` до 12 шагов).
2. **Запуск установленного CLI из DeskDive**: `agent_shell` поддерживает 14 пресетов и `custom` (авторизация сохраняется; `dsh` без `connect dsh`; `cline` требует `desktop = "off"`).
3. **Локальная работа с Ollama**: направьте `brain` на `http://127.0.0.1:11434`, задайте `max_session_micro_usd = 0` для блокировки платных облачных запросов и оставьте локальные `motor`/`verify` ([локальный режим](https://deskdive.dev/local-first/) · [лимиты бюджета](https://deskdive.dev/skydive-cost-math/)).
4. **Голос, аннотации или режим Guide**: подсветка элементов без единого клика до смены режима.

| Режим / политика | Поведение | Граница |
| --- | --- | --- |
| `Standard` | Запрашивает локальный `Confirm` для рискованных шагов | По умолчанию; MCP не может подтвердить |
| `Reduced` | Пропускает запросы для обычных правок | Явные правила, запреты и защищённый ввод активны |
| `Unattended` | Пропускает и встроенные критичные запросы | Только локальный запуск; пауза возвращает `Standard` |
| `Guide` | Только наблюдение и разметка | Без ввода до смены режима |
| `Watch` | Пассивная проверка условий (выкл. по умолчанию) | Обычная пауза может не остановить `Watch`/запись |

---

## Проверено в 4 средах рабочего стола

Эталонные сборки `acc5e6b` занимают **`14.3-18.1 MiB`** при лимите `21 MiB` (`392` пакетов `Cargo.lock`; релиз Windows использует `msvc`, `15.191 MiB` это GNU ref).

| Среда | Размер ref. | Ключевые замеры | Охват |
| --- | --- | --- | --- |
| **Linux X11** | `17.182 MiB` | `5.74 ms` 1080p, `10.74 ms` Stop, `2,791/0/12` на `X11 :98` (`066d12e`) | Захват, ввод, HUD и локальный Confirm |
| **Linux Wayland** | `18.057 MiB` | KWin `ScreenShot2` `21.24 ms`, Sway `1.0 <-> 1.5` | Только захват; ввод и `evdev` ждут железа |
| **macOS ARM64** | `14.342 MiB` | `5.57-10.63 ms p50` отпуск, Vision OCR `60.7 ms` (M4) | ScreenCaptureKit; USB HID не проверен |
| **Windows x64** | `15.191 MiB` (GNU ref) | `2.57 ms` QMP Esc, `69.09 ms` UIA FocusedEntry | WGC vs GDI `unmeasured`; релиз в `msvc` |

Полная таблица 6 сборок и ограничений: [docs/benchmarks.md](../../docs/benchmarks.md) · [inside-deskdive](https://deskdive.dev/inside-deskdive/).

---

## Архитектура

![Четырёхслойная архитектура DeskDive](../../assets/deskdive-how-it-works.png)

Четыре слоя держат защиту вне модели: вход (`ui`, `mcp`, `agent_shell`, CLI, HUD), демон с одним писателем (сокет Unix `0600` в каталоге `0700` или Named Pipe по SID) и `PolicyGate`, роутер 5 ролей с `workflow_v1`, а также 4 нативных бэкенда и опциональные `ExternalSurface`/`Frame Tap`. См. [docs/architecture.md](../../docs/architecture.md).

---

## Безопасность и границы данных

| Команда / режим | Что уходит наружу | Куда |
| --- | --- | --- |
| `deskdive self-check` | Ничего (строго офлайн) | Локально |
| `doctor` / `doctor --auth` | Проверки / HTTP-каталог с авторизацией и WS (без медиа) | Заданные эндпоинты |
| Локальная `Ollama` (`127.0.0.1`) | Ничего не уходит наружу (LAN уходит) | Loopback `127.0.0.1` |
| Облачные HTTP / Realtime API | Кадры без HUD, промпты, опционально аудио | Заданный URL |

Нет встроенной аналитики и отправки сбоев. Подробнее: [SECURITY.md](../../SECURITY.md) · [what-leaves-your-computer](https://deskdive.dev/what-leaves-your-computer/).

---

## DeskDive vs OpenAI Skydive

![Измеренные сборки и тайминги DeskDive](../../assets/deskdive-benchmarks.png)

| Параметр | DeskDive | OpenAI Skydive |
| --- | --- | --- |
| Лицензия | `MIT OR Apache-2.0` | Проприетарная |
| Модели | Любая локальная или облачная модель в 5 ролях | Только модели OpenAI |
| Платформы | Linux (X11 и Wayland), macOS, Windows | macOS и Windows ChatGPT (нет Linux) |
| Интерфейсы | TUI (8 языков), CLI 18/19 (`--json`), MCP, `agent_shell` | Приложение для рабочего стола |
| Поставка | Один бинарник (`<= 21 MiB`), свои ключи или локально | Подписка (см. страницы с датой) |

Актуальные расчёты и ограничения: [сравнение](https://deskdive.dev/openai-skydive-alternative/) · [стоимость](https://deskdive.dev/skydive-cost-math/) · [EEA/UK/CH](https://deskdive.dev/openai-skydive-alternative-eu-uk/).

---

## FAQ

- **Нужна ли GPU или платный ключ?** Нет. `self-check`, `doctor` и базовые `motor`/`verify` работают без CUDA; `Ollama` работает офлайн.
- **Заменяет ли DeskDive мой coding-агент?** Нет. Хосты запускают `deskdive mcp`, сохраняя настройки, либо DeskDive запускает установленный CLI (`dsh` без `connect dsh`; `cline` с `desktop = "off"`).
- **Что работает на Wayland, macOS и Windows?** X11 полностью; Wayland только захват; macOS и Windows нативно с оговорками в [docs/benchmarks.md](../../docs/benchmarks.md).
- **Какие данные покидают компьютер?** Локально остаются только `127.0.0.1`, `::1` и `localhost`. См. [what-leaves-your-computer](https://deskdive.dev/what-leaves-your-computer/).
- **Может ли MCP подтвердить Confirm?** Нет. Нужен локальный клик на HUD. `Unattended` включается только локально при запуске и не отменяет запреты.
- **Как проверить официальные сборки?** Качайте только с GitHub Releases или `deskdive.dev` и сверяйте `SHA256SUMS`: [SECURITY.md](../../SECURITY.md#current-signing-and-audit-status).

---

## Документация и сообщество

- **Руководства**: [Architecture](../../docs/architecture.md) · [Configuration](../../docs/configuration.md) · [CLI &amp; TUI](../../docs/cli-and-tui.md) · [Host Protocol](../../docs/host-protocol.md) · [Realtime](../../docs/realtime.md) · [Session Events](../../docs/session-events.md) · [Benchmarks](../../docs/benchmarks.md) · [macOS](../../docs/macos.md) · [Windows](../../docs/windows.md) · [Wayland &amp; X11](../../docs/wayland.md)
- **Сайт и ИИ**: [deskdive.dev](https://deskdive.dev/ru/) · [v0.5.0 Note](https://deskdive.dev/notes/v0-5-architecture/ru/) · [Privacy](https://deskdive.dev/what-leaves-your-computer/) · [`latest.json`](https://deskdive.dev/latest.json) · [`llms.txt`](https://deskdive.dev/llms.txt) · [`SKILL.md`](../../skills/deskdive/SKILL.md)
- **Сообщество**: [Discussions](https://github.com/lymvista/DeskDive/discussions) · [CONTRIBUTING.md](../../CONTRIBUTING.md) · [GOVERNANCE.md](../../GOVERNANCE.md) · [CODE_OF_CONDUCT.md](../../CODE_OF_CONDUCT.md) · [ACCESSIBILITY.md](../../ACCESSIBILITY.md) · [SECURITY.md](../../SECURITY.md#current-signing-and-audit-status) · [NOTICE](../../NOTICE) · [`MIT`](../../LICENSE-MIT) OR [`Apache-2.0`](../../LICENSE-APACHE)
