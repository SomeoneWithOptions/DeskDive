//! Persistent host registrations and separate per-invocation shell profiles.
use super::{
    ConnectOutcome, HostKind, edit_copilot_json, edit_json, edit_opencode_json, edit_standard_json,
    edit_toml,
};
use serde::{Deserialize, Serialize};
use std::{
    io,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostFormat {
    StandardJson,
    CopilotJson,
    OpenCodeJson,
    CodexToml,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HostDescriptor {
    pub host: HostKind,
    pub format: HostFormat,
    pub relative_path: &'static str,
}

pub(crate) static HOST_DESCRIPTORS: &[HostDescriptor] = &[
    HostDescriptor {
        host: HostKind::ClaudeCode,
        format: HostFormat::StandardJson,
        relative_path: ".claude.json",
    },
    HostDescriptor {
        host: HostKind::Codex,
        format: HostFormat::CodexToml,
        relative_path: ".codex/config.toml",
    },
    HostDescriptor {
        host: HostKind::OpenCode,
        format: HostFormat::OpenCodeJson,
        relative_path: ".config/opencode/opencode.json",
    },
    HostDescriptor {
        host: HostKind::Cursor,
        format: HostFormat::StandardJson,
        relative_path: ".cursor/mcp.json",
    },
    HostDescriptor {
        host: HostKind::Antigravity,
        format: HostFormat::StandardJson,
        relative_path: ".gemini/config/mcp_config.json",
    },
    HostDescriptor {
        host: HostKind::GithubCopilot,
        format: HostFormat::CopilotJson,
        relative_path: ".copilot/mcp-config.json",
    },
];

pub(crate) fn host_descriptor(host: HostKind) -> &'static HostDescriptor {
    HOST_DESCRIPTORS
        .iter()
        .find(|descriptor| descriptor.host == host)
        .expect("every HostKind has a descriptor")
}

/// Invocation overrides may replace only entries that disconnect would own.
pub(crate) fn codex_registration(raw: &str) -> io::Result<bool> {
    let document = raw
        .parse::<toml_edit::DocumentMut>()
        .map_err(|_| io::ErrorKind::InvalidData)?;
    let Some(servers) = document.get("mcp_servers") else {
        return Ok(false);
    };
    let servers = servers.as_table_like().ok_or(io::ErrorKind::InvalidData)?;
    match servers.get("deskdive") {
        None => Ok(false),
        Some(entry) if super::is_managed_toml(entry) => Ok(true),
        Some(_) => Err(io::ErrorKind::AlreadyExists.into()),
    }
}

impl HostKind {
    /// An explicit config file takes precedence over the host default.
    pub(super) fn config_path(self, host_config: Option<&Path>) -> io::Result<PathBuf> {
        let home = std::env::home_dir();
        if self == HostKind::GithubCopilot {
            return super::copilot_config_path(
                host_config,
                std::env::var_os("COPILOT_HOME").as_deref(),
                home.as_deref(),
            );
        }
        match host_config {
            Some(path) => Ok(path.to_owned()),
            None => Ok(home
                .ok_or_else(|| io::Error::other("home directory unavailable"))?
                .join(host_descriptor(self).relative_path)),
        }
    }

    pub fn default_path(self) -> io::Result<PathBuf> {
        self.config_path(None)
    }
}

pub(super) fn edit(
    host: HostKind,
    original: Option<&str>,
    binary: Option<&str>,
) -> io::Result<Option<(ConnectOutcome, String)>> {
    let edit = match host_descriptor(host).format {
        HostFormat::CodexToml => return edit_toml(original.unwrap_or_default(), binary),
        HostFormat::StandardJson => edit_standard_json,
        HostFormat::CopilotJson => edit_copilot_json,
        HostFormat::OpenCodeJson => edit_opencode_json,
    };
    let outcome = if binary.is_some() {
        ConnectOutcome::Added
    } else {
        ConnectOutcome::Removed
    };
    Ok(edit_json(original.unwrap_or("{}"), binary, edit)?.map(|next| (outcome, next)))
}

#[test]
fn every_cli_host_has_one_descriptor_with_its_original_format_and_path() {
    use HostFormat::*;
    use clap::ValueEnum;

    let hosts = HostKind::value_variants();
    assert_eq!(HOST_DESCRIPTORS.len(), hosts.len());
    for &host in hosts {
        let expected = match host {
            HostKind::ClaudeCode => (StandardJson, ".claude.json"),
            HostKind::Codex => (CodexToml, ".codex/config.toml"),
            HostKind::OpenCode => (OpenCodeJson, ".config/opencode/opencode.json"),
            HostKind::Cursor => (StandardJson, ".cursor/mcp.json"),
            HostKind::Antigravity => (StandardJson, ".gemini/config/mcp_config.json"),
            HostKind::GithubCopilot => (CopilotJson, ".copilot/mcp-config.json"),
        };
        let descriptor = host_descriptor(host);
        assert_eq!((descriptor.format, descriptor.relative_path), expected);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ShellKind {
    Claude,
    Codex,
    Agy,
    OpenCode,
    Gemini,
    Dsh,
    Cursor,
    Copilot,
    Qwen,
    Goose,
    Droid,
    Grok,
    Cline,
    Kiro,
    Custom,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShellTransport {
    Ndjson,
    #[serde(rename = "acp")]
    AcpStdio,
    Text,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum McpDelivery {
    ClaudeConfig,
    CodexOverride,
    AcpServers,
    None,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Continuation {
    ClaudeSession,
    CodexThread,
    AcpNegotiated,
    OneShot,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShellTier {
    A,
    B,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AttachmentTiming {
    EarlyBeforePrompt,
    LateAfterPrompt,
    None,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShellDescriptor {
    pub kind: ShellKind,
    pub id: &'static str,
    pub executable: &'static str,
    pub args: &'static [&'static str],
    pub transport: ShellTransport,
    pub mcp: McpDelivery,
    pub attachment_timing: AttachmentTiming,
    pub continuation: Continuation,
    pub env_set: &'static [(&'static str, &'static str)],
    pub env_scrub: &'static [&'static str],
    pub tier: ShellTier,
}

const fn acp(
    kind: ShellKind,
    id: &'static str,
    args: &'static [&'static str],
    tier: ShellTier,
) -> ShellDescriptor {
    ShellDescriptor {
        kind,
        id,
        executable: id,
        args,
        tier,
        transport: ShellTransport::AcpStdio,
        mcp: McpDelivery::AcpServers,
        attachment_timing: AttachmentTiming::EarlyBeforePrompt,
        continuation: Continuation::AcpNegotiated,
        env_set: &[],
        env_scrub: &[],
    }
}

pub(crate) static SHELL_DESCRIPTORS: &[ShellDescriptor] = {
    use ShellKind::*;
    use ShellTier::*;
    &[
        ShellDescriptor {
            kind: Claude,
            id: "claude",
            executable: "claude",
            args: &[
                "-p",
                "--input-format",
                "stream-json",
                "--output-format",
                "stream-json",
                "--verbose",
            ],
            transport: ShellTransport::Ndjson,
            mcp: McpDelivery::ClaudeConfig,
            attachment_timing: AttachmentTiming::LateAfterPrompt,
            continuation: Continuation::ClaudeSession,
            env_set: &[],
            env_scrub: &[
                "CLAUDECODE",
                "CLAUDE_CODE_ENTRYPOINT",
                "CLAUDE_CODE_SESSION_ID",
            ],
            tier: A,
        },
        ShellDescriptor {
            kind: Codex,
            id: "codex",
            executable: "codex",
            args: &["exec", "--json", "-"],
            transport: ShellTransport::Ndjson,
            mcp: McpDelivery::CodexOverride,
            attachment_timing: AttachmentTiming::LateAfterPrompt,
            continuation: Continuation::CodexThread,
            // Only a live McpBinding supplies the four invocation variables.
            env_set: &[],
            env_scrub: &["CODEX_THREAD_ID", "CODEX_SESSION_ID"],
            tier: A,
        },
        ShellDescriptor {
            env_set: &[("AGY_CLI_DISABLE_AUTO_UPDATE", "true")],
            env_scrub: &["AGY_PERMISSION_MODE", "AGY_AUTO_APPROVE"],
            ..acp(Agy, "agy", &["acp"], A)
        },
        ShellDescriptor {
            env_set: &[
                ("OPENCODE_CLIENT", "acp"),
                ("OPENCODE_ENABLE_QUESTION_TOOL", "false"),
            ],
            env_scrub: &[
                "OPENCODE_AUTH_CONTENT",
                "OPENCODE_PERMISSION",
                "OPENCODE_CONFIG_CONTENT",
                "OPENCODE_CONFIG",
                "OPENCODE_CONFIG_DIR",
            ],
            ..acp(OpenCode, "opencode", &["acp"], A)
        },
        ShellDescriptor {
            env_set: &[("NO_BROWSER", "true")],
            env_scrub: &["GEMINI_APPROVAL_MODE", "GEMINI_YOLO"],
            ..acp(
                Gemini,
                "gemini",
                &["--acp", "--approval-mode", "default"],
                A,
            )
        },
        ShellDescriptor {
            env_scrub: &["DSH_PERMISSION_MODE"],
            ..acp(Dsh, "dsh", &["--profile", "acp"], A)
        },
        // Only a validated custom profile supplies a program and fixed argv.
        // Its ACP peer may initialize the callback after receiving the prompt.
        ShellDescriptor {
            executable: "",
            attachment_timing: AttachmentTiming::LateAfterPrompt,
            ..acp(Custom, "custom", &[], A)
        },
        ShellDescriptor {
            executable: "cursor-agent",
            env_scrub: &["CURSOR_AUTO_APPROVE", "CURSOR_UNSAFE_ALLOW_ALL"],
            ..acp(Cursor, "cursor", &["--disable-auto-update", "acp"], B)
        },
        ShellDescriptor {
            env_scrub: &["COPILOT_ALLOW_ALL", "COPILOT_ASSISTED_APPROVAL"],
            ..acp(Copilot, "copilot", &["--acp"], B)
        },
        ShellDescriptor {
            env_scrub: &["QWEN_APPROVAL_MODE", "QWEN_YOLO"],
            ..acp(Qwen, "qwen", &["--acp"], B)
        },
        ShellDescriptor {
            env_scrub: &["GOOSE_MODE"],
            ..acp(Goose, "goose", &["acp"], B)
        },
        ShellDescriptor {
            env_set: &[
                ("DROID_DISABLE_AUTO_UPDATE", "true"),
                ("FACTORY_DROID_AUTO_UPDATE_ENABLED", "false"),
            ],
            ..acp(Droid, "droid", &["exec", "--output-format", "acp"], B)
        },
        acp(Grok, "grok", &["agent", "stdio"], B),
        ShellDescriptor {
            // Cline 3.0.75 ignores session/new.mcpServers.
            mcp: McpDelivery::None,
            attachment_timing: AttachmentTiming::None,
            env_set: &[("CLINE_SESSION_BACKEND_MODE", "local")],
            ..acp(Cline, "cline", &["--acp"], B)
        },
        ShellDescriptor {
            executable: "kiro-cli",
            ..acp(
                Kiro,
                "kiro",
                &["acp", "--agent-engine", "v3", "--auth-method", "cli"],
                B,
            )
        },
    ]
};

pub(crate) fn shell_descriptor(kind: ShellKind) -> Option<&'static ShellDescriptor> {
    SHELL_DESCRIPTORS
        .iter()
        .find(|descriptor| descriptor.kind == kind)
}

#[test]
fn built_in_shell_ids_are_unique_and_do_not_change_registration() {
    assert_eq!(SHELL_DESCRIPTORS.len(), 15);
    for d in SHELL_DESCRIPTORS {
        let kind: ShellKind = serde_json::from_value(d.id.into()).unwrap();
        assert_eq!(shell_descriptor(kind), Some(d));
        assert_eq!(
            d.mcp == McpDelivery::None,
            d.attachment_timing == AttachmentTiming::None
        );
    }
    let custom = shell_descriptor(ShellKind::Custom).unwrap();
    assert!(custom.executable.is_empty());
    assert_eq!(custom.attachment_timing, AttachmentTiming::LateAfterPrompt);
    assert_eq!(
        host_descriptor(HostKind::Codex).format,
        HostFormat::CodexToml
    );
}
